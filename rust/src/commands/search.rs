use crate::{
    discord::{Ctx, embed},
    setlists::{CANONICAL_SONGS, Show, get_best_recordings, get_setlists, normalize_song},
    song_finder::recording_links,
    util::Result,
};
use std::collections::HashMap;

pub async fn autocomplete(ctx: &mut Ctx) -> Result {
    let value = ctx.focused().to_lowercase();
    let choices: Vec<_> = CANONICAL_SONGS
        .iter()
        .filter(|s| value.is_empty() || s.contains(value.as_str()))
        .take(25)
        .map(|s| ((*s).to_owned(), (*s).to_owned()))
        .collect();
    ctx.autocomplete(choices).await
}

fn describe(show: &Show, best: &HashMap<String, String>) -> String {
    let links = recording_links(show, best.get(&show.date).map(String::as_str));
    let mut text = format!("**{}**  ·  {}", show.date, show.venue);
    if !links.is_empty() {
        text += &format!("\nrecordings: {links}");
    }
    if !show.note.is_empty() {
        text += &format!("\n*{}*", show.note);
    }
    text
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let raw = ctx.opt_str("song").unwrap_or("").to_owned();
    let Some(canon) = normalize_song(raw.trim()) else {
        let msg = format!("No recognised song found for **{raw}**. Use `/songs` to browse available song names.");
        return ctx.edit_text(&msg).await;
    };

    let (shows, best) = tokio::join!(get_setlists("gybe"), get_best_recordings());
    let shows = shows?;

    // Every show with the song, newest first
    let mut matching: Vec<&Show> = shows.iter().filter(|s| s.canon_songs().any(|c| c == canon)).collect();
    matching.sort_by(|a, b| b.date.cmp(&a.date));

    let (Some(last), Some(first)) = (matching.first(), matching.last()) else {
        return ctx.edit_text(&format!("**{canon}** has not been found in any show setlists.")).await;
    };

    let e = embed()
        .title(canon)
        .field("First played", describe(first, &best), false)
        .field("Last played", describe(last, &best), false)
        .field("Total shows", matching.len().to_string(), false);
    ctx.edit(&[e.build()], None).await
}
