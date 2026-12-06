use crate::{
    discord::{Ctx, embed},
    setlists::get_setlists,
    util::Result,
};

/// "2026-12-06b" → "2026-12-06"
fn strip_suffix(date: &str) -> &str {
    date.strip_suffix(|c: char| c.is_ascii_lowercase()).unwrap_or(date)
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let shows = get_setlists("gybe").await?;
    // UTC date, like new Date().toISOString()
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();

    let next = shows.iter().filter(|s| strip_suffix(&s.date) >= today.as_str()).min_by(|a, b| a.date.cmp(&b.date));
    let Some(show) = next else {
        return ctx.edit_text("No upcoming shows found.").await;
    };

    let e = embed().title("Next show").description(format!("**{}**  ·  {}", strip_suffix(&show.date), show.venue));
    ctx.edit(&[e.build()], None).await
}
