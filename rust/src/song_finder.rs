use crate::setlists::Show;
use std::collections::HashSet;

pub const PAGE_SIZE: usize = 5;

pub struct Found<'a> {
    pub show: &'a Show,
    /// How many of the query's songs the show has (unordered searches only)
    pub score: Option<usize>,
}

/// Shows matching a query of canonical song names.
/// `mode` is "any" or "all"; `order` is "unordered", "ordered" or "back-to-back".
pub fn find_shows<'a>(shows: &'a [Show], query: &[&str], mode: &str, order: &str, recordings_only: bool) -> Vec<Found<'a>> {
    let candidates = shows.iter().filter(|s| !recordings_only || !s.recordings.is_empty());

    match order {
        "back-to-back" => candidates
            .filter(|s| matches_back_to_back(s, query))
            .map(|show| Found { show, score: None })
            .collect(),
        "ordered" => candidates
            .filter(|s| matches_ordered(s, query))
            .map(|show| Found { show, score: None })
            .collect(),
        _ => {
            let min_score = if mode == "all" { query.len() } else { 1 };
            let mut results: Vec<Found> = candidates
                .filter_map(|show| {
                    let score = query.iter().filter(|q| show.canon_songs().any(|s| s == **q)).count();
                    (score >= min_score).then_some(Found { show, score: Some(score) })
                })
                .collect();
            // Stable, like Array.prototype.sort
            results.sort_by(|a, b| b.score.cmp(&a.score));
            results
        }
    }
}

fn matches_ordered(show: &Show, query: &[&str]) -> bool {
    let mut qi = 0;
    for song in show.canon_songs() {
        if query.get(qi) == Some(&song) {
            qi += 1;
        }
        if qi == query.len() {
            return true;
        }
    }
    false
}

fn matches_back_to_back(show: &Show, query: &[&str]) -> bool {
    let songs: Vec<&str> = show.canon_songs().collect();
    if query.is_empty() {
        return true;
    }
    if query.len() > songs.len() {
        return false;
    }
    songs.windows(query.len()).any(|w| w == query)
}

/// A show's setlist (matching songs in bold) and recording links (the best
/// recording in bold, as gyberecordinghelper.com marks it).
pub fn format_show(show: &Show, highlight: Option<&HashSet<&str>>, best_recording_id: Option<&str>) -> (String, String) {
    let setlist = show
        .songs
        .iter()
        .zip(&show.canon)
        .map(|(raw, canon)| match (highlight, canon) {
            (Some(set), Some(c)) if set.contains(c) => format!("**{raw}**"),
            _ => raw.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n");

    let links = recording_links(show, best_recording_id);
    let recordings = if links.is_empty() { String::new() } else { format!("recordings: {links}") };
    (setlist, recordings)
}

/// "[[1]](url) **[[2]](url)**"
pub fn recording_links(show: &Show, best_recording_id: Option<&str>) -> String {
    show.recordings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let link = format!("[[{}]]({})", i + 1, r.url);
            if best_recording_id.is_some_and(|best| best == r.id) { format!("**{link}**") } else { link }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// (clamped page, total pages) and that page's slice of `results`.
pub fn paginate<T>(results: &[T], page: i64) -> (&[T], usize, usize) {
    let total_pages = results.len().div_ceil(PAGE_SIZE).max(1);
    let page = page.clamp(0, total_pages as i64 - 1) as usize;
    let end = ((page + 1) * PAGE_SIZE).min(results.len());
    (&results[page * PAGE_SIZE..end], total_pages, page)
}
