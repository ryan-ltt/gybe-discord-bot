//! gyberecordinghelper.com users, from the site's public Supabase project.

use crate::{
    util::{Result, now_ms},
    web,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

// Same public Supabase project and publishable key the website uses (its config.js)
const SUPABASE_URL: &str = "https://jouivrvbgyqtyvrrcwcs.supabase.co/rest/v1";
const SUPABASE_KEY: &str = "sb_publishable_6y2HvnhrMSBXFxbn2m2qkw_0cCi1j83";
const TTL_MS: i64 = 10 * 60 * 1000;
const PAGE_SIZE: usize = 1000; // Supabase's max rows per request

/// Public profiles in the order the site lists them: (user_id, username)
type Profiles = Vec<(String, String)>;

pub struct UserStats {
    pub username: String,
    pub attended: u32,
    pub listened: u32,
}

#[derive(Default)]
pub struct ShowUsers {
    pub listened: Vec<String>,
    pub attended: Vec<String>,
}

static PROFILES: Mutex<Option<(Arc<Profiles>, i64)>> = Mutex::new(None);
static STATS: Mutex<Option<(Arc<Vec<UserStats>>, i64)>> = Mutex::new(None);

async fn query<T: serde::de::DeserializeOwned>(table: &str, params: &[(&str, &str)]) -> Result<T> {
    let auth = format!("Bearer {SUPABASE_KEY}");
    let url = format!("{SUPABASE_URL}/{table}?{}", web::query(params));
    web::get_json(&url, &[("apikey", SUPABASE_KEY), ("authorization", &auth)], table).await
}

fn fresh<T>(cache: &Mutex<Option<(Arc<T>, i64)>>) -> Option<Arc<T>> {
    let guard = cache.lock().unwrap();
    let (data, at) = guard.as_ref()?;
    (now_ms() - at < TTL_MS).then(|| data.clone())
}

async fn get_public_profiles() -> Result<Arc<Profiles>> {
    if let Some(data) = fresh(&PROFILES) {
        return Ok(data);
    }
    #[derive(Deserialize)]
    struct Row {
        user_id: String,
        username: Option<String>,
    }
    let rows: Vec<Row> =
        query("profiles", &[("select", "user_id,username"), ("is_public", "eq.true"), ("order", "created_at.asc")]).await?;
    let data: Arc<Profiles> =
        Arc::new(rows.into_iter().filter_map(|r| Some((r.user_id, r.username?))).collect());
    *PROFILES.lock().unwrap() = Some((data.clone(), now_ms()));
    Ok(data)
}

#[derive(Deserialize)]
struct TrackingRow {
    user_id: String,
    #[serde(default)]
    show_date: Option<String>,
    #[serde(default)]
    attended: Option<bool>,
    #[serde(default)]
    listened: Option<bool>,
}

/// Public profiles with their attended and listened show counts, matching
/// gyberecordinghelper.com/#users. Only the counts are kept.
pub async fn get_user_stats() -> Result<Arc<Vec<UserStats>>> {
    if let Some(data) = fresh(&STATS) {
        return Ok(data);
    }
    let profiles = get_public_profiles().await?;
    let index: HashMap<&str, usize> = profiles.iter().enumerate().map(|(i, (id, _))| (id.as_str(), i)).collect();
    let mut stats: Vec<UserStats> =
        profiles.iter().map(|(_, name)| UserStats { username: name.clone(), attended: 0, listened: 0 }).collect();

    // Filtering to public users happens here rather than in the URL, which a
    // long list of ids would push past length limits
    let limit = PAGE_SIZE.to_string();
    for offset in (0..).step_by(PAGE_SIZE) {
        let offset = offset.to_string();
        let page: Vec<TrackingRow> = query(
            "show_tracking",
            &[
                ("select", "user_id,attended,listened"),
                ("or", "(attended.eq.true,listened.eq.true)"),
                ("order", "user_id,show_date"),
                ("limit", &limit),
                ("offset", &offset),
            ],
        )
        .await?;
        for row in &page {
            let Some(&i) = index.get(row.user_id.as_str()) else { continue };
            if row.attended == Some(true) {
                stats[i].attended += 1;
            }
            if row.listened == Some(true) {
                stats[i].listened += 1;
            }
        }
        if page.len() < PAGE_SIZE {
            break;
        }
    }

    let data = Arc::new(stats);
    *STATS.lock().unwrap() = Some((data.clone(), now_ms()));
    Ok(data)
}

/// Public users who listened to or attended each show on a YYYY-MM-DD date,
/// keyed by show date (several shows on one day get a letter suffix).
pub async fn get_show_users(date: &str) -> Result<BTreeMap<String, ShowUsers>> {
    let like = format!("like.{date}*");
    let params = [
        ("select", "user_id,show_date,attended,listened"),
        ("show_date", like.as_str()),
        ("or", "(attended.eq.true,listened.eq.true)"),
    ];
    let (profiles, rows) =
        tokio::try_join!(get_public_profiles(), query::<Vec<TrackingRow>>("show_tracking", &params))?;
    let names: HashMap<&str, &str> = profiles.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();

    let mut by_show: BTreeMap<String, ShowUsers> = BTreeMap::new();
    for row in rows {
        let Some(name) = names.get(row.user_id.as_str()) else { continue };
        let show = by_show.entry(row.show_date.unwrap_or_default()).or_default();
        if row.listened == Some(true) {
            show.listened.push((*name).to_owned());
        }
        if row.attended == Some(true) {
            show.attended.push((*name).to_owned());
        }
    }
    for show in by_show.values_mut() {
        show.listened.sort_by_key(|n| (n.to_lowercase(), n.clone()));
        show.attended.sort_by_key(|n| (n.to_lowercase(), n.clone()));
    }
    Ok(by_show)
}
