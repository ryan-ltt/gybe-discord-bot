use crate::{
    discord::{Ctx, embed, escape_markdown},
    users::{UserStats, get_user_stats},
    util::Result,
};

const TOP_N: usize = 10;

fn board(users: &[UserStats], key: fn(&UserStats) -> u32) -> String {
    let mut rows: Vec<&UserStats> = users.iter().filter(|u| key(u) > 0).collect();
    rows.sort_by_key(|u| std::cmp::Reverse(key(u))); // stable: ties keep the site's order
    rows.truncate(TOP_N);
    if rows.is_empty() {
        return "Nobody yet".to_owned();
    }
    rows.iter()
        .enumerate()
        .map(|(i, u)| format!("{}. {} — {}", i + 1, escape_markdown(&u.username), key(u)))
        .collect::<Vec<_>>()
        .join("\n")
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    ctx.defer().await?;
    let users = match get_user_stats().await {
        Ok(users) => users,
        Err(err) => {
            eprintln!("Failed to load user stats: {err}");
            return ctx.edit_text("Could not load user stats from gyberecordinghelper.com right now.").await;
        }
    };

    let e = embed()
        .title("Show leaderboards")
        .url("https://gyberecordinghelper.com/#users")
        .description(format!("{} public profiles", users.len()))
        .field("Shows attended", board(&users, |u| u.attended), true)
        .field("Shows listened", board(&users, |u| u.listened), true);
    ctx.edit(&[e.build()], None).await
}
