use crate::{
    discord::{Ctx, embed, guild_emoji_by_name},
    util::Result,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use twilight_model::channel::message::Embed;

const LISTENING_PARTY_CHANNEL: &str = "listening-party";

static RUNNING: AtomicBool = AtomicBool::new(false);

fn number(title: String) -> Vec<Embed> {
    vec![embed().title(title).build()]
}

pub async fn execute(ctx: &mut Ctx) -> Result {
    if ctx.channel_name() != Some(LISTENING_PARTY_CHANNEL) {
        let msg = format!("This command can only be used in #{LISTENING_PARTY_CHANNEL}.");
        return ctx.reply_ephemeral(&msg).await;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return ctx.reply_ephemeral("A countdown is already running!").await;
    }

    let result: Result = async {
        let go = ctx
            .guild_id()
            .and_then(|g| guild_emoji_by_name(g, "LETSFUCKINGGOOOOO"))
            .unwrap_or_else(|| "🎉".to_owned());

        ctx.reply_embeds(number("10".to_owned())).await?;
        for i in (0..=9).rev() {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let title = if i == 0 { format!("GO!!!!!!!!!!!!!!!!!!! {go}") } else { i.to_string() };
            ctx.edit(&number(title), None).await?;
        }
        Ok(())
    }
    .await;
    RUNNING.store(false, Ordering::SeqCst);
    result
}
