mod clueless;
mod countdown;
mod find;
mod heard;
mod leaderboard;
mod next;
mod random;
mod search;
mod setlist;
mod songs;

use crate::{
    discord::Ctx,
    util::Result,
};
use twilight_model::application::{
    command::{Command, CommandType},
    interaction::{InteractionData, InteractionType},
};
use twilight_util::builder::command::{BooleanBuilder, CommandBuilder, StringBuilder, UserBuilder};

/// Slash command definitions, for registering with Discord.
pub fn definitions() -> Vec<Command> {
    let chat = |name: &str, description: &str| CommandBuilder::new(name, description, CommandType::ChatInput);
    let band = || {
        StringBuilder::new("band", "Band (default: Godspeed You! Black Emperor)").required(false).autocomplete(true)
    };
    vec![
        chat("find", "Find shows containing selected songs")
            .option(
                StringBuilder::new("songs", "Songs to search for, comma-separated (e.g. \"gathering storm, moya\")")
                    .required(true)
                    .autocomplete(true),
            )
            .option(StringBuilder::new("mode", "Match mode (default: any)").required(false).choices([
                ("any — shows with at least one match, ranked by count", "any"),
                ("all — shows containing every selected song", "all"),
            ]))
            .option(StringBuilder::new("order", "Song order (default: unordered)").required(false).choices([
                ("unordered — songs can appear anywhere", "unordered"),
                ("ordered — songs appear in chosen order (gaps ok)", "ordered"),
                ("back-to-back — songs appear consecutively", "back-to-back"),
            ]))
            .option(BooleanBuilder::new("recordings_only", "Only show shows with archive.org recordings").required(false))
            .build(),
        chat("songs", "Browse all canonical song names")
            .option(StringBuilder::new("search", "Filter by substring (case-insensitive)").required(false))
            .option(StringBuilder::new("sort", "Sort order").required(false).choices([
                ("alphabetical", "alpha"),
                ("most played", "most"),
                ("least played", "least"),
            ]))
            .build(),
        chat("setlist", "Look up a show by date")
            .option(StringBuilder::new("date", "Show date in YYYY-MM-DD format").required(true))
            .option(band())
            .build(),
        chat("random", "Get a random show")
            .option(
                BooleanBuilder::new("recordings_only", "Only pick from shows with archive.org recordings").required(false),
            )
            .option(band())
            .build(),
        chat("countdown", "Countdown from 10 to GO!").build(),
        chat("search", "See the first and last time a song was played")
            .option(StringBuilder::new("song", "Song name").required(true).autocomplete(true))
            .build(),
        chat("next", "See the next upcoming show").build(),
        chat("clueless", "Clueless reaction leaderboards")
            .option(StringBuilder::new("period", "Time period (default: all time)").required(false).choices([
                ("All time", "all"),
                ("This year", "year"),
                ("This month", "month"),
            ]))
            .option(
                UserBuilder::new("user", "Show this person's clueless profile instead of the leaderboards").required(false),
            )
            .build(),
        chat("leaderboard", "Most shows attended and listened to by gyberecordinghelper.com users").build(),
        chat("heard", "Which gyberecordinghelper.com users have listened to or attended a show")
            .option(StringBuilder::new("date", "Show date in YYYY-MM-DD format").required(true))
            .build(),
    ]
}

async fn run(ctx: &mut Ctx) -> Result {
    match ctx.interaction.kind {
        InteractionType::ApplicationCommandAutocomplete => {
            let name = ctx.command().map(|c| c.name.clone()).unwrap_or_default();
            match name.as_str() {
                "find" => find::autocomplete(ctx).await,
                "search" => search::autocomplete(ctx).await,
                "setlist" | "random" => setlist::band_autocomplete(ctx).await,
                _ => Ok(()),
            }
        }
        InteractionType::MessageComponent => {
            let Some(InteractionData::MessageComponent(data)) = &ctx.interaction.data else { return Ok(()) };
            let custom_id = data.custom_id.clone();
            let parts: Vec<&str> = custom_id.split('_').collect();
            match parts[0] {
                "find" => find::handle_button(ctx, &parts).await,
                "songs" | "songssort" => songs::handle_button(ctx, &parts).await,
                _ => Ok(()),
            }
        }
        InteractionType::ApplicationCommand => {
            let name = ctx.command().map(|c| c.name.clone()).unwrap_or_default();
            match name.as_str() {
                "find" => find::execute(ctx).await,
                "songs" => songs::execute(ctx).await,
                "setlist" => setlist::execute(ctx).await,
                "random" => random::execute(ctx).await,
                "countdown" => countdown::execute(ctx).await,
                "search" => search::execute(ctx).await,
                "next" => next::execute(ctx).await,
                "clueless" => clueless::execute(ctx).await,
                "leaderboard" => leaderboard::execute(ctx).await,
                "heard" => heard::execute(ctx).await,
                _ => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

pub async fn handle(interaction: twilight_model::application::interaction::Interaction) {
    let mut ctx = Ctx::new(interaction);
    if let Err(err) = run(&mut ctx).await {
        eprintln!("Interaction failed: {err}");
        // Autocomplete can't show an error message
        if ctx.interaction.kind != InteractionType::ApplicationCommandAutocomplete {
            ctx.report_error().await;
        }
    }
}
