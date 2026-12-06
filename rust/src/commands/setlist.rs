use crate::{
    discord::{Ctx, embed},
    setlists::{get_bands, get_best_recordings, get_setlists},
    song_finder::format_show,
    util::{Result, is_date, truncate},
};

/// Band picker shared by /setlist and /random
pub async fn band_autocomplete(ctx: &mut Ctx) -> Result {
    let focused = ctx.focused().to_lowercase();
    let bands = get_bands().await?;
    let choices: Vec<_> = bands
        .iter()
        .filter(|b| b.name.to_lowercase().contains(&focused))
        .take(25)
        .map(|b| (b.name.clone(), b.slug.clone()))
        .collect();
    ctx.autocomplete(choices).await
}

/// The band's name to show as the embed author, for anything but GY!BE.
pub async fn band_name(slug: &str) -> Result<Option<String>> {
    if slug == "gybe" {
        return Ok(None);
    }
    Ok(get_bands().await?.iter().find(|b| b.slug == slug).map(|b| b.name.clone()))
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let date = ctx.opt_str("date").unwrap_or("").trim().to_owned();
    let band = ctx.opt_str("band").filter(|s| !s.is_empty()).unwrap_or("gybe").to_owned();

    if !is_date(&date) {
        return ctx.edit_text("Please provide a date in YYYY-MM-DD format (e.g. `1997-10-05`).").await;
    }

    let (shows, name, best) = tokio::join!(get_setlists(&band), band_name(&band), get_best_recordings());
    let (shows, name) = (shows?, name?);
    let matching: Vec<_> = shows.iter().filter(|s| s.date.starts_with(&date)).collect();

    if matching.is_empty() {
        return ctx.edit_text("No show played on this date.").await;
    }
    if matching.iter().all(|s| s.songs.is_empty()) {
        return ctx.edit_text("No setlist available for this show.").await;
    }

    let embeds: Vec<_> = matching
        .iter()
        .map(|show| {
            let (setlist, recordings) = format_show(show, None, best.get(&show.date).map(String::as_str));
            let mut lines = vec![setlist];
            if !recordings.is_empty() {
                lines.push(format!("\n{recordings}"));
            }
            if !show.note.is_empty() {
                lines.push(format!("*{}*", show.note));
            }
            let text = lines.join("\n");
            let mut e = embed().title(format!("{}  ·  {}", show.date, show.venue)).description(truncate(&text, 4096));
            if let Some(name) = &name {
                e = e.author(name.clone());
            }
            e.build()
        })
        .collect();
    ctx.edit(&embeds, None).await
}
