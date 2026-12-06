//! Who has posted in the home server recently: user id → time of their latest
//! message. Only ids and times are kept, never content.

use crate::{
    discord::bot,
    util::{Result, now_ms, read_json, snowflake_ms, source_data_dir, write_json},
};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
};
use twilight_model::{
    channel::ChannelType,
    guild::Permissions,
    id::{Id, marker::GuildMarker},
};
use twilight_util::permission_calculator::PermissionCalculator;

pub const ACTIVE_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_BACKFILL_PAGES: usize = 2; // up to 200 messages per channel

// Backfill skips these categories and channels: they're bot output, logs or
// announcements, so they cost time to read without saying who's active.
// Names are compared loosely (case, emoji, punctuation and "&" vs "and" ignored).
const SKIP_CATEGORIES: &[&str] = &["administration", "server", "updates and archives", "constellation news", "invites"];
const SKIP_CHANNELS: &[&str] = &["bot-commands", "last-fm"];

#[derive(Default)]
struct State {
    last_seen: HashMap<u64, i64>,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

fn file() -> std::path::PathBuf {
    source_data_dir().join("activity.json")
}

fn normalize_name(name: &str) -> String {
    let lower = name.to_lowercase().replace('&', " and ");
    let mut out = String::with_capacity(lower.len());
    let mut gap = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(ch);
        } else {
            gap = true;
        }
    }
    out
}

fn prune(state: &mut State) {
    let cutoff = now_ms() - ACTIVE_WINDOW_MS;
    state.last_seen.retain(|_, ts| *ts >= cutoff);
}

pub fn save() {
    let mut state = STATE.lock().unwrap();
    if !state.dirty {
        return;
    }
    prune(&mut state);
    if let Err(err) = write_json(&file(), &state.last_seen, false) {
        eprintln!("[activity] Save failed: {err}");
        return;
    }
    state.dirty = false;
}

pub fn record(user_id: u64, timestamp: i64) {
    let mut state = STATE.lock().unwrap();
    if state.last_seen.get(&user_id).copied().unwrap_or(0) >= timestamp {
        return;
    }
    state.last_seen.insert(user_id, timestamp);
    state.dirty = true;
}

pub fn active_user_ids() -> HashSet<u64> {
    let mut state = STATE.lock().unwrap();
    prune(&mut state);
    state.last_seen.keys().copied().collect()
}

/// Rebuilds recent activity from channel history. Only used when there's
/// nothing on disk (e.g. after a redeploy wipes the file).
async fn backfill(guild_id: Id<GuildMarker>) -> Result {
    let http = &bot().http;
    let me = *bot().user_id.get().ok_or("not ready")?;
    let guild = http.guild(guild_id).await?.model().await?;
    let member = http.guild_member(guild_id, me).await?.model().await?;
    let channels = http.guild_channels(guild_id).await?.model().await?;

    let everyone = guild.roles.iter().find(|r| r.id.cast() == guild_id).map_or(Permissions::empty(), |r| r.permissions);
    let member_roles: Vec<_> = guild
        .roles
        .iter()
        .filter(|r| member.roles.contains(&r.id))
        .map(|r| (r.id, r.permissions))
        .collect();
    let calc = PermissionCalculator::new(guild_id, me, everyone, &member_roles).owner_id(guild.owner_id);
    let needed = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;

    let names: HashMap<_, _> = channels.iter().map(|c| (c.id, c.name.as_deref().unwrap_or(""))).collect();
    let is_skipped = |c: &twilight_model::channel::Channel| {
        SKIP_CHANNELS.iter().any(|s| normalize_name(s) == normalize_name(c.name.as_deref().unwrap_or("")))
            || c.parent_id.and_then(|p| names.get(&p)).is_some_and(|parent| {
                let parent = normalize_name(parent);
                SKIP_CATEGORIES.iter().any(|s| normalize_name(s) == parent)
            })
    };

    let readable = channels.iter().filter(|c| {
        matches!(c.kind, ChannelType::GuildText | ChannelType::GuildAnnouncement)
            && calc
                .clone()
                .in_channel(c.kind, c.permission_overwrites.as_deref().unwrap_or_default())
                .contains(needed)
    });
    let (skipped, channels): (Vec<_>, Vec<_>) = readable.partition(|c| is_skipped(c));
    if !skipped.is_empty() {
        let list: Vec<_> = skipped.iter().map(|c| format!("#{}", c.name.as_deref().unwrap_or(""))).collect();
        println!("[activity] Skipping {}", list.join(", "));
    }

    // A message id encodes when it was sent, so channels whose latest message is
    // older than the window (archives, dead channels) can be skipped without a fetch.
    let cutoff = now_ms() - ACTIVE_WINDOW_MS;
    let (recent, idle): (Vec<_>, Vec<_>) =
        channels.into_iter().partition(|c| c.last_message_id.is_some_and(|id| snowflake_ms(id.get()) >= cutoff));
    if !idle.is_empty() {
        println!("[activity] Skipping {} channels with no messages in the last 7 days", idle.len());
    }

    for channel in recent {
        let name = channel.name.as_deref().unwrap_or("");
        let mut before = None;
        let mut read = 0;
        let mut authors = HashSet::new();
        let result: Result = async {
            for _ in 0..MAX_BACKFILL_PAGES {
                let batch = match before {
                    Some(id) => http.channel_messages(channel.id).before(id).limit(100).await?,
                    None => http.channel_messages(channel.id).limit(100).await?,
                }
                .models()
                .await?;
                read += batch.len();
                for msg in &batch {
                    let sent = snowflake_ms(msg.id.get());
                    if sent >= cutoff && !msg.author.bot {
                        record(msg.author.id.get(), sent);
                        authors.insert(msg.author.id);
                    }
                }
                let Some(oldest) = batch.last() else { break };
                if batch.len() < 100 || snowflake_ms(oldest.id.get()) < cutoff {
                    break;
                }
                before = Some(oldest.id);
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => println!("[activity] #{name}: {read} messages read, {} active members", authors.len()),
            Err(err) => eprintln!("[activity] Backfill failed for #{name}: {err}"),
        }
    }
    Ok(())
}

pub async fn init(guild_id: Id<GuildMarker>) {
    {
        let mut state = STATE.lock().unwrap();
        if let Some(saved) = read_json::<HashMap<u64, i64>>(&file()) {
            state.last_seen = saved;
        }
        prune(&mut state);
    }
    if STATE.lock().unwrap().last_seen.is_empty() {
        println!("[activity] No saved activity, backfilling from channel history...");
        if let Err(err) = backfill(guild_id).await {
            eprintln!("[activity] Backfill failed: {err}");
        }
        STATE.lock().unwrap().dirty = true;
        save();
    }
    println!("[activity] {} members active in the last 7 days", STATE.lock().unwrap().last_seen.len());
}

#[cfg(test)]
mod tests {
    #[test]
    fn normalizes_names() {
        assert_eq!(super::normalize_name("📣 Updates & Archives"), "updates and archives");
        assert_eq!(super::normalize_name("bot-commands"), "bot commands");
    }
}
