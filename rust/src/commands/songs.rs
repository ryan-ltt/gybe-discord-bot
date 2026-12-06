use crate::{
    discord::{Ctx, button, embed, row},
    setlists::{CANONICAL_SONGS, get_setlists},
    util::Result,
};
use std::collections::HashMap;
use twilight_model::channel::message::{Component, Embed, component::ButtonStyle};

const PAGE_SIZE: usize = 20;

async fn song_counts() -> Result<HashMap<&'static str, usize>> {
    let shows = get_setlists("gybe").await?;
    let mut counts = HashMap::new();
    for show in shows.iter() {
        for song in show.canon_songs() {
            *counts.entry(song).or_default() += 1;
        }
    }
    Ok(counts)
}

fn sort_songs(mut songs: Vec<&'static str>, sort: &str, counts: Option<&HashMap<&str, usize>>) -> Vec<&'static str> {
    let Some(counts) = counts else { return songs };
    let count = |s: &str| counts.get(s).copied().unwrap_or(0);
    let alpha = |a: &str, b: &str| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b));
    match sort {
        "most" => songs.sort_by(|a, b| count(b).cmp(&count(a)).then(alpha(a, b))),
        "least" => songs.sort_by(|a, b| count(a).cmp(&count(b)).then(alpha(a, b))),
        _ => {}
    }
    songs
}

async fn render(search: &str, sort: &str, page: usize) -> Result<Option<(Embed, Vec<Component>)>> {
    let filtered: Vec<&'static str> =
        CANONICAL_SONGS.iter().copied().filter(|s| search.is_empty() || s.contains(search)).collect();
    if filtered.is_empty() {
        return Ok(None);
    }
    let counts = if sort == "alpha" { None } else { Some(song_counts().await?) };
    let sorted = sort_songs(filtered, sort, counts.as_ref());
    let total_pages = sorted.len().div_ceil(PAGE_SIZE).max(1);
    Ok(Some((build_embed(&sorted, search, sort, counts.as_ref(), page, total_pages), components(page, total_pages, search, sort))))
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let search = ctx.opt_str("search").unwrap_or("").trim().to_lowercase();
    let sort = ctx.opt_str("sort").filter(|s| !s.is_empty()).unwrap_or("alpha").to_owned();

    match render(&search, &sort, 0).await? {
        Some((embed, components)) => ctx.edit(&[embed], Some(&components)).await,
        None => ctx.edit_text(&format!("No songs found matching **{search}**.")).await,
    }
}

pub async fn handle_button(ctx: &mut Ctx, parts: &[&str]) -> Result {
    // parts: ['songs', page, sort, ...search (may be empty)]
    let page: usize = parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let sort = parts.get(2).copied().filter(|s| !s.is_empty()).unwrap_or("alpha");
    let search = parts.get(3..).map(|rest| rest.join("_")).unwrap_or_default();

    // Errors here are only logged, as in the JS bot
    let result: Result = async {
        ctx.defer_update().await?;
        if let Some((embed, components)) = render(&search, sort, page).await? {
            ctx.edit(&[embed], Some(&components)).await?;
        }
        Ok(())
    }
    .await;
    if let Err(err) = result {
        eprintln!("songs handleButton error: {err}");
    }
    Ok(())
}

fn build_embed(
    songs: &[&str],
    search: &str,
    sort: &str,
    counts: Option<&HashMap<&str, usize>>,
    page: usize,
    total_pages: usize,
) -> Embed {
    let start = (page * PAGE_SIZE).min(songs.len());
    let end = ((page + 1) * PAGE_SIZE).min(songs.len());
    let sort_label = match sort {
        "most" => " (most played)",
        "least" => " (least played)",
        _ => "",
    };
    let title = if search.is_empty() {
        format!("All songs — {} total{sort_label}", songs.len())
    } else {
        let plural = if songs.len() == 1 { "" } else { "s" };
        format!("Songs matching \"{search}\" — {} result{plural}{sort_label}", songs.len())
    };
    let mut lines: Vec<String> = songs[start..end]
        .iter()
        .map(|s| match counts {
            Some(c) => format!("{s} — {}", c.get(s).copied().unwrap_or(0)),
            None => (*s).to_owned(),
        })
        .collect();
    if total_pages > 1 {
        lines.push(format!("\nPage {} of {total_pages}", page + 1));
    }
    embed().title(title).description(lines.join("\n")).build()
}

fn components(page: usize, total_pages: usize, search: &str, sort: &str) -> Vec<Component> {
    let mut rows = Vec::new();
    if total_pages > 1 {
        let page = page as i64;
        rows.push(row(vec![
            button(format!("songs_{}_{sort}_{search}", page - 1), "← Previous", ButtonStyle::Secondary, page <= 0),
            button(
                format!("songs_{}_{sort}_{search}", page + 1),
                "Next →",
                ButtonStyle::Secondary,
                page >= total_pages as i64 - 1,
            ),
        ]));
    }
    let sort_button = |value: &str, label: &str| {
        let current = sort == value;
        let style = if current { ButtonStyle::Primary } else { ButtonStyle::Secondary };
        button(format!("songssort_0_{value}_{search}"), label, style, current)
    };
    rows.push(row(vec![sort_button("alpha", "A–Z"), sort_button("most", "Most played"), sort_button("least", "Least played")]));
    rows
}
