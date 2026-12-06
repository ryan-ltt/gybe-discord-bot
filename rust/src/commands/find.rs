use crate::{
    discord::{Ctx, button, embed, row},
    setlists::{CANONICAL_SONGS, get_best_recordings, get_setlists, normalize_song},
    song_finder::{Found, find_shows, format_show, paginate},
    util::{Result, truncate},
};
use std::collections::{HashMap, HashSet};
use twilight_model::channel::message::{Component, Embed, component::ButtonStyle};

pub async fn autocomplete(ctx: &mut Ctx) -> Result {
    // Autocomplete the last token in a comma-separated list
    let full = ctx.focused().to_owned();
    let parts: Vec<&str> = full.split(',').collect();
    let (earlier, last) = parts.split_at(parts.len() - 1);
    let prefix = earlier.iter().map(|p| p.trim()).collect::<Vec<_>>().join(", ");
    let token = last[0].trim().to_lowercase();
    let already: HashSet<&str> = earlier.iter().filter_map(|p| normalize_song(p.trim())).collect();

    let choices = CANONICAL_SONGS
        .iter()
        .filter(|s| !already.contains(*s) && (token.is_empty() || s.contains(token.as_str())))
        .take(25)
        .map(|s| {
            let value = if prefix.is_empty() { (*s).to_owned() } else { format!("{prefix}, {s}") };
            // Discord caps choices at 100 characters
            let value = if value.chars().count() > 100 { (*s).to_owned() } else { value };
            (value.clone(), value)
        })
        .collect::<Vec<_>>();
    ctx.autocomplete(choices).await
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;

    let raw = ctx.opt_str("songs").unwrap_or("");
    let songs: Vec<&'static str> = raw.split(',').filter_map(|s| normalize_song(s.trim())).collect();
    if songs.is_empty() {
        return ctx.edit_text("No recognised songs found. Use `/songs` to browse available song names.").await;
    }

    let mode = ctx.opt_str("mode").filter(|s| !s.is_empty()).unwrap_or("any").to_owned();
    let order = ctx.opt_str("order").filter(|s| !s.is_empty()).unwrap_or("unordered").to_owned();
    let recordings_only = ctx.opt_bool("recordings_only").unwrap_or(false);

    let (shows, best) = tokio::join!(get_setlists("gybe"), get_best_recordings());
    let shows = shows?;
    let results = find_shows(&shows, &songs, &mode, &order, recordings_only);

    if results.is_empty() {
        let msg = format!("No shows found matching **{}** (mode: {mode}, order: {order}).", songs.join(", "));
        return ctx.edit_text(&msg).await;
    }

    let (embed, components) = page(&results, &songs, &mode, &order, recordings_only, 0, &best);
    ctx.edit(&[embed], Some(&components)).await
}

pub async fn handle_button(ctx: &mut Ctx, parts: &[&str]) -> Result {
    // parts: ['find', page, mode, order, recordingsOnly, ...songs]
    if parts.len() < 6 {
        return Ok(());
    }
    let page_number: i64 = parts[1].parse().unwrap_or(0);
    let (mode, order) = (parts[2], parts[3]);
    let recordings_only = parts[4] == "1";
    let joined = parts[5..].join("_");
    let songs: Vec<&str> = joined.split('|').collect();

    ctx.defer_update().await?;
    let (shows, best) = tokio::join!(get_setlists("gybe"), get_best_recordings());
    let shows = shows?;
    let results = find_shows(&shows, &songs, mode, order, recordings_only);

    let (embed, components) = page(&results, &songs, mode, order, recordings_only, page_number, &best);
    ctx.edit(&[embed], Some(&components)).await
}

fn page(
    results: &[Found],
    songs: &[&str],
    mode: &str,
    order: &str,
    recordings_only: bool,
    page: i64,
    best: &HashMap<String, String>,
) -> (Embed, Vec<Component>) {
    let (slice, total_pages, page) = paginate(results, page);
    let highlight: HashSet<&str> = songs.iter().copied().collect();

    let mut description = format!("Query: **{}**  ·  mode: `{mode}`  ·  order: `{order}`", songs.join(", "));
    if total_pages > 1 {
        description += &format!("\nPage {} of {total_pages}", page + 1);
    }
    description += "\n[Visit gyberecordinghelper.com for more features](https://gyberecordinghelper.com)";

    let plural = if results.len() == 1 { "" } else { "s" };
    let mut e = embed().title(format!("Song Finder — {} show{plural} found", results.len())).description(description);

    for found in slice {
        let show = found.show;
        let (setlist, recordings) = format_show(show, Some(&highlight), best.get(&show.date).map(String::as_str));
        let score = found.score.map(|s| format!(" ({s}/{})", songs.len())).unwrap_or_default();
        let value = [setlist.as_str(), recordings.as_str(), show.note.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let value = truncate(&value, 1024);
        e = e.field(
            format!("{}  ·  {}{score}", show.date, show.venue),
            if value.is_empty() { "\u{200b}" } else { value },
            false,
        );
    }

    let components = if total_pages > 1 {
        let id = |p: i64| {
            format!("find_{p}_{mode}_{order}_{}_{}", if recordings_only { 1 } else { 0 }, songs.join("|"))
        };
        let page = page as i64;
        vec![row(vec![
            button(id(page - 1), "← Previous", ButtonStyle::Secondary, page <= 0),
            button(id(page + 1), "Next →", ButtonStyle::Secondary, page >= total_pages as i64 - 1),
        ])]
    } else {
        Vec::new()
    };
    (e.build(), components)
}
