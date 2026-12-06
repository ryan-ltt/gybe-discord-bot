//! How many messages each clued user has sent in the home server, from
//! Discord's message search, for clueless rates.

use crate::{
    discord::bot,
    util::{Result, data_dir, now_ms, read_json, write_json},
    web,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const RECHECK_AFTER_MS: i64 = 7 * 24 * 60 * 60 * 1000;
// Discord's shared author id for every deleted account; its count means nothing
const DELETED_USER: u64 = 456226577798135808;

/// n: messages sent in the server; at: when n was last checked via search.
/// Between checks, n goes up by one for each message seen live.
#[derive(Serialize, Deserialize, Clone, Copy)]
struct Count {
    n: u64,
    at: i64,
}

#[derive(Default)]
struct State {
    counts: HashMap<u64, Count>,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
static REFRESHING: AtomicBool = AtomicBool::new(false);

fn file() -> std::path::PathBuf {
    data_dir().join("message-counts.json")
}

pub fn load() {
    STATE.lock().unwrap().counts = read_json(&file()).unwrap_or_default();
}

pub fn save() {
    let mut state = STATE.lock().unwrap();
    if !state.dirty {
        return;
    }
    if let Err(err) = write_json(&file(), &state.counts, false) {
        eprintln!("[messageCounts] Save failed: {err}");
        return;
    }
    state.dirty = false;
}

/// Counts a live message. Users who haven't been searched yet are left for refresh.
pub fn record(user_id: u64) {
    let mut state = STATE.lock().unwrap();
    if let Some(entry) = state.counts.get_mut(&user_id) {
        entry.n += 1;
        state.dirty = true;
    }
}

pub fn get(user_id: u64) -> Option<u64> {
    STATE.lock().unwrap().counts.get(&user_id).map(|c| c.n)
}

/// Every known count, for computing rates without locking per user.
pub fn snapshot() -> HashMap<u64, u64> {
    STATE.lock().unwrap().counts.iter().map(|(id, c)| (*id, c.n)).collect()
}

fn header_secs(res: &web::Response, name: &str) -> Option<f64> {
    res.headers.get(name)?.to_str().ok()?.parse().ok()
}

/// Total messages by one author, from Discord's message search.
async fn search_count(guild_id: u64, user_id: u64) -> Result<Option<u64>> {
    #[derive(Deserialize)]
    struct SearchResult {
        total_results: Option<u64>,
        retry_after: Option<f64>,
    }
    // Only the total is used; the default 25 matching messages cost ~30KB each call
    let url = format!("https://discord.com/api/v10/guilds/{guild_id}/messages/search?author_id={user_id}&limit=1");
    let auth = format!("Bot {}", bot().token);
    let mut attempts = 0;
    while attempts < 5 {
        let res = web::get(&url, &[("authorization", &auth)]).await?;
        // Search is heavily rate limited: wait out a 429 without counting it,
        // as discord.js's REST client does
        if res.status.as_u16() == 429 {
            let wait = res.json::<SearchResult>().ok().and_then(|r| r.retry_after);
            let wait = wait.or_else(|| header_secs(&res, "retry-after")).unwrap_or(5.0);
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
            continue;
        }
        if !res.status.is_success() {
            return Err(format!("search returned {}", res.status.as_u16()).into());
        }
        // Pace the next call before the bucket runs dry
        if res.headers.get("x-ratelimit-remaining").is_some_and(|v| v == "0") {
            if let Some(wait) = header_secs(&res, "x-ratelimit-reset-after") {
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
            }
        }
        let result: SearchResult = res.json()?;
        if let Some(total) = result.total_results {
            return Ok(Some(total));
        }
        // Discord answers 202 with retry_after while it's still indexing
        tokio::time::sleep(Duration::from_secs_f64(result.retry_after.unwrap_or(2.0))).await;
        attempts += 1;
    }
    Ok(None)
}

/// Searches message totals for the given users who have never been checked or
/// were last checked over a week ago, which also corrects for deleted messages
/// and anything sent while the bot was offline. Search is slow (~2.5s per
/// user), so run it in the background.
pub async fn refresh(guild_id: u64, user_ids: HashSet<u64>) {
    if REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let stale: Vec<u64> = {
        let state = STATE.lock().unwrap();
        user_ids
            .into_iter()
            .filter(|id| *id != DELETED_USER && now_ms() - state.counts.get(id).map_or(0, |c| c.at) >= RECHECK_AFTER_MS)
            .collect()
    };
    let mut updated = 0;
    for &user_id in &stale {
        match search_count(guild_id, user_id).await {
            Ok(Some(n)) => {
                let mut state = STATE.lock().unwrap();
                state.counts.insert(user_id, Count { n, at: now_ms() });
                state.dirty = true;
                updated += 1;
            }
            Ok(None) => {}
            Err(err) => eprintln!("[messageCounts] Search failed for {user_id}: {err}"),
        }
    }
    REFRESHING.store(false, Ordering::SeqCst);
    save();
    if !stale.is_empty() {
        println!("[messageCounts] Checked {updated}/{} users", stale.len());
    }
}
