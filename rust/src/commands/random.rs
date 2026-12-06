use super::setlist::band_name;
use crate::{
    discord::{Ctx, embed},
    setlists::{get_best_recordings, get_setlists},
    song_finder::format_show,
    util::{Result, truncate},
};

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let recordings_only = ctx.opt_bool("recordings_only").unwrap_or(false);
    let band = ctx.opt_str("band").filter(|s| !s.is_empty()).unwrap_or("gybe").to_owned();

    let (shows, name, best) = tokio::join!(get_setlists(&band), band_name(&band), get_best_recordings());
    let (shows, name) = (shows?, name?);
    let pool: Vec<_> =
        shows.iter().filter(|s| !s.songs.is_empty() && (!recordings_only || !s.recordings.is_empty())).collect();

    if pool.is_empty() {
        return ctx.edit_text("No shows found matching your criteria.").await;
    }

    let show = pool[fastrand::usize(..pool.len())];
    let (setlist, recordings) = format_show(show, None, best.get(&show.date).map(String::as_str));
    let mut lines = vec![setlist];
    if !recordings.is_empty() {
        lines.push(recordings);
    }
    if !show.note.is_empty() {
        lines.push(format!("*{}*", show.note));
    }
    let text = lines.join("\n");

    let mut e = embed().title(format!("{}  ·  {}", show.date, show.venue)).description(truncate(text.trim(), 4096));
    if let Some(name) = name {
        e = e.author(name);
    }
    ctx.edit(&[e.build()], None).await
}
