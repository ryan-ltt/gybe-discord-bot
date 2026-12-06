//! Once a week someone active is picked, and on that day (midnight to
//! midnight Toronto time) the bot reacts clueless to everything they post.

use crate::{
    activity,
    discord::{bot, fetch_members, user_tag},
    util::{Result, data_dir, read_json, toronto_today, write_json},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

const DAYS_BETWEEN_PICKS: i64 = 7;

#[derive(Serialize, Deserialize, Default)]
struct Target {
    #[serde(rename = "userId", default, skip_serializing_if = "Option::is_none")]
    user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
}

fn file() -> std::path::PathBuf {
    // In DATA_DIR like the other live state, so the week's pick survives redeploys
    data_dir().join("weeklyTarget.json")
}

async fn pick_new_target() -> Result<u64> {
    let members = fetch_members(bot().home_guild, |m| (!m.user.bot).then(|| (m.user.id.get(), user_tag(&m.user)))).await?;
    // Prefer people who've posted in the last week; fall back to anyone if it's been dead
    let active_ids = activity::active_user_ids();
    let active: Vec<_> = members.iter().filter(|(id, _)| active_ids.contains(id)).collect();
    let pool: Vec<_> = if active.is_empty() { members.iter().collect() } else { active.clone() };
    let (id, tag) = pool.get(fastrand::usize(..pool.len().max(1))).ok_or("no members to pick from")?;

    let today = toronto_today().to_string();
    write_json(&file(), &Target { user_id: Some(id.to_string()), date: Some(today) }, true)?;
    let from = if active.is_empty() { format!("all {}", members.len()) } else { format!("{} active", active.len()) };
    println!("[weeklyTarget] New target: {tag} ({id}) from {from} members");
    Ok(*id)
}

/// The user to react to today, picking a new one if a week has passed.
/// None on the days in between picks.
pub async fn current() -> Result<Option<u64>> {
    let data: Target = read_json(&file()).unwrap_or_default();
    let today = toronto_today();
    let picked = data.date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let user = data.user_id.as_deref().and_then(|id| id.parse::<u64>().ok());
    match (user, picked) {
        (Some(user), Some(picked)) if (today - picked).num_days() < DAYS_BETWEEN_PICKS => {
            Ok((picked == today).then_some(user))
        }
        _ => pick_new_target().await.map(Some),
    }
}
