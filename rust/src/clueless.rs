//! Clueless reaction stats for the home server.

use crate::{
    discord::{bot, is_known_bot},
    message_counts,
    util::{Result, data_dir, read_json, sf, sf_vec, snowflake_ms, source_data_dir, toronto_date, toronto_today, write_json, year_month},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{LazyLock, Mutex},
};
use twilight_model::{
    channel::message::EmojiReactionType,
    gateway::{GatewayReaction, event::Event},
};

pub const CLUELESS_EMOJI: u64 = 537217074745966593;
// Fewer messages than this and one lucky post skews the clueless rate
pub const MIN_RATE_MESSAGES: u64 = 1000;

/// One clued message: its channel, author and everyone who reacted. A message
/// id encodes when it was sent, so no timestamps are stored.
#[derive(Serialize, Deserialize)]
struct Entry {
    #[serde(with = "sf")]
    c: u64,
    #[serde(with = "sf")]
    a: u64,
    #[serde(with = "sf_vec")]
    r: Vec<u64>,
}

#[derive(Serialize, Deserialize, Default)]
struct StatsFile {
    #[serde(rename = "historyScannedAt", default)]
    history_scanned_at: Option<String>,
    #[serde(default)]
    messages: HashMap<u64, Entry>,
}

#[derive(Deserialize)]
struct HistoryFile {
    #[serde(rename = "scannedAt")]
    scanned_at: String,
    messages: HashMap<u64, Entry>,
}

#[derive(Default)]
struct State {
    file: StatsFile,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

fn stats_file() -> std::path::PathBuf {
    data_dir().join("clueless.json")
}

/// Written by scripts/clueless-history.js and committed; merged in once per scan
fn history_file() -> std::path::PathBuf {
    source_data_dir().join("clueless-history.json")
}

/// The scan writes scannedAt first, so it can be checked without parsing the
/// whole multi-MB file on every start.
fn read_scanned_at() -> Option<String> {
    let mut buf = [0u8; 128];
    let n = std::fs::File::open(history_file()).ok()?.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let rest = head.strip_prefix(r#"{"scannedAt":""#)?;
    Some(rest[..rest.find('"')?].to_owned())
}

fn add_clue(state: &mut State, message_id: u64, channel_id: u64, author_id: u64, reactor_id: u64) {
    let entry = state.file.messages.entry(message_id).or_insert_with(|| Entry { c: channel_id, a: author_id, r: Vec::new() });
    if entry.r.contains(&reactor_id) {
        return;
    }
    entry.r.push(reactor_id);
    state.dirty = true;
}

pub fn load() {
    let mut state = STATE.lock().unwrap();
    state.file = read_json(&stats_file()).unwrap_or_default();

    let scanned_at = read_scanned_at();
    let current = state.file.history_scanned_at.clone();
    if scanned_at.is_none() || scanned_at != current {
        if let Some(history) = read_json::<HistoryFile>(&history_file()) {
            if Some(&history.scanned_at) != current.as_ref() {
                // Union with what's live: the scan can't know about reactions since it ran
                for (id, entry) in history.messages {
                    for reactor in entry.r {
                        add_clue(&mut state, id, entry.c, entry.a, reactor);
                    }
                }
                println!("[clueless] Merged history scanned {}", history.scanned_at);
                state.file.history_scanned_at = Some(history.scanned_at);
                state.dirty = true;
            }
        }
    }
    let count = state.file.messages.len();
    drop(state);
    save();
    println!("[clueless] Loaded {count} clueless messages");
}

pub fn save() {
    let mut state = STATE.lock().unwrap();
    if !state.dirty {
        return;
    }
    if let Err(err) = write_json(&stats_file(), &state.file, false) {
        eprintln!("[clueless] Save failed: {err}");
        return;
    }
    state.dirty = false;
}

fn remove_clue(message_id: u64, reactor_id: u64) {
    let mut state = STATE.lock().unwrap();
    let Some(entry) = state.file.messages.get_mut(&message_id) else { return };
    if !entry.r.contains(&reactor_id) {
        return;
    }
    entry.r.retain(|id| *id != reactor_id);
    if entry.r.is_empty() {
        state.file.messages.remove(&message_id);
    }
    state.dirty = true;
}

fn remove_message(message_id: u64) {
    let mut state = STATE.lock().unwrap();
    if state.file.messages.remove(&message_id).is_some() {
        state.dirty = true;
    }
}

fn is_clueless(emoji: &EmojiReactionType) -> bool {
    matches!(emoji, EmojiReactionType::Custom { id, .. } if id.get() == CLUELESS_EMOJI)
}

async fn reaction_added(r: &GatewayReaction) -> Result {
    let me = bot().me();
    if !is_clueless(&r.emoji) || r.member.as_ref().is_some_and(|m| m.user.bot) || r.user_id.get() == me {
        return Ok(());
    }
    let (author_id, author_is_bot) = match r.message_author_id {
        Some(author) => (author.get(), author.get() == me || is_known_bot(author.get())),
        None => {
            let msg = bot().http.message(r.channel_id, r.message_id).await?.model().await?;
            (msg.author.id.get(), msg.author.bot)
        }
    };
    if !author_is_bot {
        add_clue(&mut STATE.lock().unwrap(), r.message_id.get(), r.channel_id.get(), author_id, r.user_id.get());
    }
    Ok(())
}

/// Applies a gateway event. Reaction events arrive whether or not the message
/// is cached and carry the message author's id, so stats need no message cache.
pub async fn handle_event(event: &Event) -> Result {
    let home = Some(bot().home_guild);
    match event {
        Event::ReactionAdd(r) if r.guild_id == home => reaction_added(r).await?,
        Event::ReactionRemove(r) if r.guild_id == home && is_clueless(&r.emoji) => {
            remove_clue(r.message_id.get(), r.user_id.get());
        }
        Event::ReactionRemoveEmoji(r) if r.guild_id == bot().home_guild && is_clueless(&r.emoji) => {
            remove_message(r.message_id.get());
        }
        Event::ReactionRemoveAll(r) if r.guild_id == home => remove_message(r.message_id.get()),
        Event::MessageDelete(m) if m.guild_id == home => remove_message(m.id.get()),
        Event::MessageDeleteBulk(m) if m.guild_id == home => {
            for id in &m.ids {
                remove_message(id.get());
            }
        }
        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Stats

#[derive(Clone, Copy, PartialEq)]
pub enum Period {
    Month,
    Year,
    All,
}

impl Period {
    pub fn parse(s: &str) -> Self {
        match s {
            "month" => Self::Month,
            "year" => Self::Year,
            _ => Self::All,
        }
    }
}

pub struct TopMessage {
    pub message_id: u64,
    pub channel_id: u64,
    pub author_id: Option<u64>,
    pub count: usize,
}

pub struct RateRow {
    pub user_id: u64,
    pub per_hundred: f64,
    pub sent: u64,
}

pub struct Stats {
    pub total: usize,
    pub received: Vec<(u64, usize)>,
    pub given: Vec<(u64, usize)>,
    pub messages: Vec<TopMessage>,
    pub rates: Vec<RateRow>,
}

pub struct Rate {
    pub per_hundred: f64,
    pub sent: u64,
    pub rank: Option<usize>,
    pub of: usize,
}

pub struct Profile {
    pub received: usize,
    pub rank: Option<usize>,
    pub clued_messages: usize,
    pub given: usize,
    pub self_clues: usize,
    pub best_streak: usize,
    pub fans: Vec<(u64, usize)>,
    pub targets: Vec<(u64, usize)>,
    pub messages: Vec<TopMessage>,
    pub rate: Option<Rate>,
}

/// Highest counts first; ties by id so the order is stable between calls
fn top_counts(counts: HashMap<u64, usize>, limit: usize) -> Vec<(u64, usize)> {
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rows.truncate(limit);
    rows
}

fn top_messages(mut rows: Vec<TopMessage>) -> Vec<TopMessage> {
    rows.sort_unstable_by(|a, b| b.count.cmp(&a.count).then(a.message_id.cmp(&b.message_id)));
    rows.truncate(5);
    rows
}

/// Everyone with at least MIN_RATE_MESSAGES known messages, by reacts per 100
/// messages sent, highest first. Message counts are all time, so this only
/// makes sense for Period::All.
fn rates(received: &HashMap<u64, usize>) -> Vec<RateRow> {
    let counts = message_counts::snapshot();
    let mut rows: Vec<RateRow> = received
        .iter()
        .filter_map(|(&user_id, &reacts)| {
            let sent = *counts.get(&user_id)?;
            (sent >= MIN_RATE_MESSAGES).then(|| RateRow { user_id, per_hundred: 100.0 * reacts as f64 / sent as f64, sent })
        })
        .collect();
    rows.sort_unstable_by(|a, b| b.per_hundred.total_cmp(&a.per_hundred).then(a.user_id.cmp(&b.user_id)));
    rows
}

/// Everyone who has been clued, for refreshing message counts.
pub fn clued_authors() -> HashSet<u64> {
    STATE.lock().unwrap().file.messages.values().map(|m| m.a).collect()
}

/// Calls `f` with (message id, entry, sent date) for each message sent in the
/// period. Messages count toward the period they were sent in.
fn for_each_in(period: Period, mut f: impl FnMut(u64, &Entry, NaiveDate)) {
    let (year, month) = year_month(toronto_today());
    let state = STATE.lock().unwrap();
    for (&id, entry) in &state.file.messages {
        let date = toronto_date(snowflake_ms(id));
        let (y, m) = year_month(date);
        let keep = match period {
            Period::All => true,
            Period::Year => y == year,
            Period::Month => y == year && m == month,
        };
        if keep {
            f(id, entry, date);
        }
    }
}

pub fn get_stats(period: Period, limit: usize) -> Stats {
    let mut received: HashMap<u64, usize> = HashMap::new();
    let mut given: HashMap<u64, usize> = HashMap::new();
    let mut top = Vec::new();
    let mut total = 0;

    for_each_in(period, |message_id, e, _| {
        total += e.r.len();
        *received.entry(e.a).or_default() += e.r.len();
        for id in &e.r {
            *given.entry(*id).or_default() += 1;
        }
        top.push(TopMessage { message_id, channel_id: e.c, author_id: Some(e.a), count: e.r.len() });
    });

    let mut rate_rows = if period == Period::All { rates(&received) } else { Vec::new() };
    rate_rows.truncate(limit);
    Stats {
        total,
        received: top_counts(received, limit),
        given: top_counts(given, limit),
        messages: top_messages(top),
        rates: rate_rows,
    }
}

/// Most consecutive days in a set of dates
fn longest_streak(days: HashSet<NaiveDate>) -> usize {
    let mut days: Vec<_> = days.into_iter().collect();
    days.sort_unstable();
    let (mut best, mut current) = (0, 0);
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        current = if previous.is_some_and(|p| p.succ_opt() == Some(day)) { current + 1 } else { 1 };
        best = best.max(current);
        previous = Some(day);
    }
    best
}

/// One person's clueless stats for a period.
pub fn get_profile(user_id: u64, period: Period, limit: usize) -> Profile {
    let mut received: HashMap<u64, usize> = HashMap::new(); // everyone's, to rank the user
    let mut fans: HashMap<u64, usize> = HashMap::new();
    let mut targets: HashMap<u64, usize> = HashMap::new();
    let mut days = HashSet::new();
    let (mut clued_messages, mut given, mut self_clues) = (0, 0, 0);
    let mut top = Vec::new();

    for_each_in(period, |message_id, e, date| {
        *received.entry(e.a).or_default() += e.r.len();

        if e.a == user_id {
            clued_messages += 1;
            days.insert(date);
            top.push(TopMessage { message_id, channel_id: e.c, author_id: None, count: e.r.len() });
            for &id in &e.r {
                if id != user_id {
                    *fans.entry(id).or_default() += 1;
                }
            }
        }

        if e.r.contains(&user_id) {
            given += 1;
            if e.a == user_id {
                self_clues += 1;
            } else {
                *targets.entry(e.a).or_default() += 1;
            }
        }
    });

    let received_count = received.get(&user_id).copied().unwrap_or(0);
    let rate = match message_counts::get(user_id) {
        Some(sent) if period == Period::All && sent > 0 => {
            let board = rates(&received);
            let index = board.iter().position(|r| r.user_id == user_id);
            Some(Rate {
                per_hundred: 100.0 * received_count as f64 / sent as f64,
                sent,
                rank: index.map(|i| i + 1), // unranked under MIN_RATE_MESSAGES
                of: board.len(),
            })
        }
        _ => None,
    };
    let rank = (received_count > 0).then(|| received.values().filter(|&&n| n > received_count).count() + 1);

    Profile {
        received: received_count,
        rank,
        clued_messages,
        given,
        self_clues,
        best_streak: longest_streak(days),
        fans: top_counts(fans, limit),
        targets: top_counts(targets, limit),
        messages: top_messages(top),
        rate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaks() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let days = ["2024-02-28", "2024-02-29", "2024-03-01", "2024-03-05", "2024-03-06"].map(d);
        assert_eq!(longest_streak(days.into_iter().collect()), 3);
        assert_eq!(longest_streak(HashSet::new()), 0);
    }

    /// Prints stats for DATA_DIR's clueless.json, for comparing with the JS bot:
    ///   DATA_DIR=... cargo test stats_dump -- --ignored --nocapture
    #[test]
    #[ignore]
    fn stats_dump() {
        load();
        for (name, period) in [("all", Period::All), ("year", Period::Year), ("month", Period::Month)] {
            let s = get_stats(period, 10);
            let counts = |rows: &[(u64, usize)]| rows.iter().map(|r| r.1).collect::<Vec<_>>();
            let top: Vec<_> = s.messages.iter().map(|m| m.count).collect();
            println!("STATS {name} total={} received={:?} given={:?} top={top:?}", s.total, counts(&s.received), counts(&s.given));
            if let Some(&(user, _)) = s.received.first() {
                let p = get_profile(user, period, 5);
                println!(
                    "PROFILE {name} {user} received={} rank={:?} clued={} given={} self={} streak={} fans={:?} targets={:?}",
                    p.received, p.rank, p.clued_messages, p.given, p.self_clues, p.best_streak, counts(&p.fans), counts(&p.targets)
                );
            }
        }
    }

    #[test]
    fn round_trips_the_js_format() {
        let json = r#"{"historyScannedAt":"2026-11-09T19:30:17.865Z","messages":{"1405730423337779240":{"c":"537024587385405445","a":"166251128877481984","r":["686273846365782035","1328783387212775480"]}}}"#;
        let file: StatsFile = serde_json::from_str(json).unwrap();
        let entry = &file.messages[&1405730423337779240];
        assert_eq!(entry.a, 166251128877481984);
        assert_eq!(entry.r, vec![686273846365782035, 1328783387212775480]);
        assert_eq!(serde_json::to_string(&file).unwrap(), json);
    }
}
