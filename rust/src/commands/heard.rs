use crate::{
    discord::{Ctx, embed, escape_markdown},
    setlists::get_setlists,
    users::get_show_users,
    util::{Result, is_date},
};
use std::collections::HashMap;

const FIELD_LIMIT: usize = 1024;

/// As many names as an embed field allows, then how many were left out.
fn name_list(names: &[String]) -> String {
    if names.is_empty() {
        return "Nobody yet".to_owned();
    }
    let escaped: Vec<String> = names.iter().map(|n| escape_markdown(n)).collect();
    let mut text = escaped.join(", ");
    let mut shown = escaped.len();
    while text.chars().count() > FIELD_LIMIT && shown > 0 {
        shown -= 1;
        text = format!("{} and {} more", escaped[..shown].join(", "), escaped.len() - shown);
    }
    text
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let date = ctx.opt_str("date").unwrap_or("").trim().to_owned();
    if !is_date(&date) {
        return ctx.edit_text("Please provide a date in YYYY-MM-DD format (e.g. `1997-10-05`).").await;
    }

    let by_show = match get_show_users(&date).await {
        Ok(by_show) => by_show,
        Err(err) => {
            eprintln!("Failed to load show users: {err}");
            return ctx.edit_text("Could not load user data from gyberecordinghelper.com right now.").await;
        }
    };
    if by_show.is_empty() {
        return ctx.edit_text("No public users have listened to or attended a show on this date.").await;
    }

    // Venues are only a label, so carry on without them if setlists won't load
    let shows = get_setlists("gybe").await.ok();
    let venues: HashMap<&str, &str> =
        shows.iter().flat_map(|s| s.iter()).map(|s| (s.date.as_str(), s.venue.as_str())).collect();

    let embeds: Vec<_> = by_show
        .iter()
        .map(|(show_date, users)| {
            let title = match venues.get(show_date.as_str()) {
                Some(venue) => format!("{show_date}  ·  {venue}"),
                None => show_date.clone(),
            };
            embed()
                .title(title)
                .field(format!("Listened ({})", users.listened.len()), name_list(&users.listened), false)
                .field(format!("Attended ({})", users.attended.len()), name_list(&users.attended), false)
                .build()
        })
        .collect();
    ctx.edit(&embeds, None).await
}
