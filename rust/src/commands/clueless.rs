use crate::{
    clueless::{CLUELESS_EMOJI, MIN_RATE_MESSAGES, Period, RateRow, TopMessage, get_profile, get_stats},
    discord::{Ctx, EmbedBuilder, avatar_url, bot, emoji_by_id, embed},
    util::{Result, month_label, thousands, toronto_today},
};
use chrono::Datelike;
use twilight_model::{channel::message::Embed, user::User};

fn period_label(period: Period) -> String {
    let today = toronto_today();
    match period {
        Period::Month => month_label(today),
        Period::Year => today.year().to_string(),
        Period::All => "All time".to_owned(),
    }
}

fn leaderboard(rows: &[(u64, usize)]) -> String {
    if rows.is_empty() {
        return "Nobody yet".to_owned();
    }
    rows.iter().enumerate().map(|(i, (id, n))| format!("{}. <@{id}> — {n}", i + 1)).collect::<Vec<_>>().join("\n")
}

fn rate_board(rows: &[RateRow]) -> String {
    if rows.is_empty() {
        return "Message counts are still loading".to_owned();
    }
    rows.iter()
        .enumerate()
        .map(|(i, r)| format!("{}. <@{}> — {:.1} ({} msgs)", i + 1, r.user_id, r.per_hundred, thousands(r.sent)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Stats are always the home server's, even when the command is used elsewhere
fn message_list(rows: &[TopMessage]) -> String {
    let guild = bot().home_guild;
    rows.iter()
        .enumerate()
        .map(|(i, m)| {
            let link = format!("https://discord.com/channels/{guild}/{}/{}", m.channel_id, m.message_id);
            let by = m.author_id.map(|a| format!(" by <@{a}>")).unwrap_or_default();
            format!("{}. [{} ×]({link}) in <#{}>{by}", i + 1, m.count, m.channel_id)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn titled(text: String) -> EmbedBuilder {
    embed().title(text.trim().to_owned())
}

fn profile_embed(user: &User, nick: Option<&str>, period: Period, emoji: &str) -> Embed {
    let name = nick.or(user.global_name.as_deref()).unwrap_or(&user.name);
    let p = get_profile(user.id.get(), period, 5);

    let e = titled(format!("{emoji} {name}'s clueless profile — {}", period_label(period))).thumbnail(avatar_url(user));
    if p.received == 0 && p.given == 0 {
        return e.description("No clueless reactions in this period yet.").build();
    }

    let mut received = format!("**Received:** {} on {} messages", p.received, p.clued_messages);
    if let Some(rank) = p.rank {
        received += &format!(" (avg {:.2}, rank #{rank})", p.received as f64 / p.clued_messages as f64);
    }
    let mut given = format!("**Given:** {}", p.given);
    if p.self_clues > 0 {
        given += &format!(" ({} on their own messages)", p.self_clues);
    }
    let mut lines = vec![received, given];
    if let Some(rate) = &p.rate {
        let rank = rate.rank.map(|r| format!(", rank #{r} of {}", rate.of)).unwrap_or_default();
        lines.push(format!(
            "**Clueless rate:** {:.1} per 100 messages ({} sent{rank})",
            rate.per_hundred,
            thousands(rate.sent)
        ));
    }
    if p.best_streak > 1 {
        lines.push(format!("**Longest streak:** clued {} days in a row", p.best_streak));
    }

    let mut e = e
        .description(lines.join("\n"))
        .field("Biggest fans", leaderboard(&p.fans), true)
        .field("Favourite targets", leaderboard(&p.targets), true);
    if !p.messages.is_empty() {
        e = e.field("Most clueless messages", message_list(&p.messages), false);
    }
    e.build()
}

fn stats_embed(period: Period, emoji: &str) -> Embed {
    let stats = get_stats(period, 10);
    let e = titled(format!("{emoji} Clueless stats — {}", period_label(period)));
    if stats.total == 0 {
        return e.description("No clueless reactions in this period yet.").build();
    }

    let mut e = e
        .description(format!("{} clueless reactions", stats.total))
        .field("Most clueless (received)", leaderboard(&stats.received), true)
        .field("Clues given", leaderboard(&stats.given), true);
    // Message counts are all time, so rates only fit the all-time board
    if period == Period::All {
        e = e.field(
            format!("Clueless rate (reacts per 100 messages, {}+ sent)", thousands(MIN_RATE_MESSAGES)),
            rate_board(&stats.rates),
            false,
        );
    }
    e.field("Most clueless messages", message_list(&stats.messages), false).build()
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    let period = Period::parse(ctx.opt_str("period").unwrap_or("all"));
    let emoji = emoji_by_id(CLUELESS_EMOJI).unwrap_or_default();

    let embed = match ctx.opt_user("user") {
        Some((user, nick)) => profile_embed(user, nick, period, &emoji),
        None => stats_embed(period, &emoji),
    };
    // Mentions inside an embed render as names without pinging anyone
    ctx.reply_embeds(vec![embed]).await
}
