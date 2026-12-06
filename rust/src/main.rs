//! Rust port of the GYBE setlist Discord bot.
//!
//!   gybe-bot           run the bot
//!   gybe-bot deploy    register slash commands (CLIENT_ID, optional GUILD_ID)
//!
//! Reads .env and src/data from the repo root, so the Bun and Rust bots share
//! configuration and data files. Run one at a time: both would react to the
//! weekly target and write the same files.

mod activity;
mod clueless;
mod commands;
mod discord;
mod message_counts;
mod setlists;
mod song_finder;
mod users;
mod util;
mod weekly_target;
mod web;

use discord::bot;
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_gateway::{EventTypeFlags, Intents, Shard, ShardId, StreamExt};
use twilight_http::request::channel::reaction::RequestReactionType;
use twilight_model::{gateway::event::Event, gateway::payload::incoming::GuildCreate, id::Id};
use util::Result;

const SAVE_INTERVAL: Duration = Duration::from_secs(5 * 60);
const MEMORY_LOG_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// The weekly target, but only on their day
static CURRENT_TARGET: Mutex<Option<u64>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Railway's graph counts the whole container; this shows what the process itself holds
fn log_memory() {
    match memory_stats::memory_stats() {
        Some(m) => println!(
            "[memory] rss {}MB, virtual {}MB",
            m.physical_mem / 1_048_576,
            m.virtual_mem / 1_048_576
        ),
        None => println!("[memory] unavailable"),
    }
}

fn save_all() {
    activity::save();
    clueless::save();
    message_counts::save();
}

/// Paths in the bot are relative to the repo root (src/data, .env), so let
/// `cargo run` work from rust/ as well.
fn find_repo_root() {
    if !Path::new("src/data").is_dir() && Path::new("../src/data").is_dir() {
        let _ = std::env::set_current_dir("..");
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        eprintln!("Set {name} in .env");
        std::process::exit(1);
    })
}

async fn deploy() -> Result {
    let token = env("DISCORD_TOKEN");
    let client_id: u64 = env("CLIENT_ID").parse()?;
    let http = twilight_http::Client::new(token);
    let interaction = http.interaction(Id::new(client_id));
    let commands = commands::definitions();
    println!("Registering {} slash commands...", commands.len());
    let (registered, scope) = match std::env::var("GUILD_ID").ok().filter(|s| !s.is_empty()) {
        Some(guild) => {
            let res = interaction.set_guild_commands(Id::new(guild.parse()?), &commands).await?;
            (res.models().await?.len(), format!("guild {guild}"))
        }
        None => (interaction.set_global_commands(&commands).await?.models().await?.len(), "globally".to_owned()),
    };
    println!("Successfully registered {registered} commands {scope}.");
    Ok(())
}

/// Runs `job` every day at `hour`:00 Toronto time (EST/EDT handled by the tz database).
fn daily_at<F, Fut>(hour: u32, job: F)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(util::until_next_toronto_hour(hour)).await;
            job().await;
        }
    });
}

async fn update_target() {
    match weekly_target::current().await {
        Ok(target) => *CURRENT_TARGET.lock().unwrap() = target,
        Err(err) => eprintln!("[weeklyTarget] Failed to check target: {err}"),
    }
}

async fn refresh_counts() {
    message_counts::refresh(bot().home_guild.get(), clueless::clued_authors()).await;
}

/// Everything that needs the home server, once per process like client.once('ready')
async fn on_first_ready() {
    log_memory();
    activity::init(bot().home_guild).await;
    update_target().await;

    // At midnight Toronto time, check whether the target's day is over or a new week's pick is due
    daily_at(0, update_target);

    // Message totals for clueless rates come from search, which is slow, so it
    // runs in the background: now for anyone missing, then nightly for anyone
    // clued since or not checked in a week
    tokio::spawn(refresh_counts());
    daily_at(4, refresh_counts);

    // Learn which members are bots, so reactions on their messages are skipped
    tokio::spawn(async {
        if let Err(err) = discord::fetch_members(bot().home_guild, |_| None::<()>).await {
            eprintln!("[members] Failed to list members: {err}");
        }
    });
}

async fn handle_event(event: Event) -> Result {
    let home = bot().home_guild;
    let event = match event {
        Event::InteractionCreate(interaction) => {
            commands::handle(interaction.0).await;
            return Ok(());
        }
        other => other,
    };
    match &event {
        Event::Ready(ready) => {
            let _ = bot().app_id.set(ready.application.id);
            let _ = bot().user_id.set(ready.user.id);
            println!("Ready! Logged in as {}", ready.user.name);
            if !STARTED.swap(true, Ordering::SeqCst) {
                on_first_ready().await;
            }
        }
        Event::GuildCreate(guild) => {
            if let GuildCreate::Available(guild) = guild.as_ref() {
                discord::set_guild_emojis(guild.id, &guild.emojis);
                for member in &guild.members {
                    discord::note_user(&member.user);
                }
            }
        }
        Event::GuildEmojisUpdate(update) => discord::set_guild_emojis(update.guild_id, &update.emojis),
        Event::MessageCreate(msg) => {
            discord::note_user(&msg.author);
            // The bot is in other servers too, but everything here is home-server only
            if msg.author.bot || msg.guild_id != Some(home) {
                return Ok(());
            }
            let author = msg.author.id.get();
            activity::record(author, util::now_ms());
            message_counts::record(author);
            if *CURRENT_TARGET.lock().unwrap() != Some(author) {
                return Ok(());
            }
            let emoji = RequestReactionType::Custom { id: Id::new(clueless::CLUELESS_EMOJI), name: None };
            if let Err(err) = bot().http.create_reaction(msg.channel_id, msg.id, &emoji).await {
                eprintln!("[weeklyTarget] Failed to react: {err}");
            }
        }
        _ => {
            if let Err(err) = clueless::handle_event(&event).await {
                eprintln!("[clueless] Failed to record reaction: {err}");
            }
        }
    }
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

async fn run() -> Result {
    let token = env("DISCORD_TOKEN");
    let home_guild = Id::new(env("HOME_GUILD_ID").parse()?);
    discord::init(token.clone(), home_guild);

    clueless::load();
    message_counts::load();

    tokio::spawn(async {
        let mut tick = tokio::time::interval(SAVE_INTERVAL);
        tick.tick().await;
        loop {
            tick.tick().await;
            save_all();
        }
    });
    tokio::spawn(async {
        let mut tick = tokio::time::interval(MEMORY_LOG_INTERVAL);
        tick.tick().await;
        loop {
            tick.tick().await;
            log_memory();
        }
    });

    let intents =
        Intents::GUILDS | Intents::GUILD_MEMBERS | Intents::GUILD_MESSAGES | Intents::GUILD_MESSAGE_REACTIONS;
    // Every other event type is skipped before it's parsed
    let wanted = EventTypeFlags::READY
        | EventTypeFlags::GUILD_CREATE
        | EventTypeFlags::GUILD_EMOJIS_UPDATE
        | EventTypeFlags::MESSAGE_CREATE
        | EventTypeFlags::MESSAGE_DELETE
        | EventTypeFlags::MESSAGE_DELETE_BULK
        | EventTypeFlags::REACTION_ADD
        | EventTypeFlags::REACTION_REMOVE
        | EventTypeFlags::REACTION_REMOVE_ALL
        | EventTypeFlags::REACTION_REMOVE_EMOJI
        | EventTypeFlags::INTERACTION_CREATE;
    let mut shard = Shard::new(ShardId::ONE, token, intents);

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);
    let mut close_reason = None;
    loop {
        let item = tokio::select! {
            item = shard.next_event(wanted) => item,
            _ = &mut shutdown => break,
        };
        // The shard only ends on a fatal close, like a bad token or disallowed intents
        let Some(item) = item else {
            save_all();
            return Err(close_reason.unwrap_or_else(|| "gateway connection ended".to_owned()).into());
        };
        match item {
            Ok(Event::GatewayClose(frame)) => {
                let reason = match frame {
                    Some(f) => format!("gateway closed: {} {}", f.code, f.reason),
                    None => "gateway closed".to_owned(),
                };
                eprintln!("[gateway] {reason}, reconnecting unless it's fatal");
                close_reason = Some(reason);
            }
            Ok(event) => {
                tokio::spawn(async move {
                    if let Err(err) = handle_event(event).await {
                        eprintln!("Event failed: {err}");
                    }
                });
            }
            // The shard reconnects on its own; these are just reported
            Err(err) => eprintln!("[gateway] {err}"),
        }
    }

    save_all();
    Ok(())
}

fn main() {
    find_repo_root();
    let _ = dotenvy::dotenv();
    // ring rather than aws-lc-rs: it builds on Windows without CMake/NASM. Its
    // deprecation is only about lacking post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    // One thread is plenty for a bot this size and keeps memory down
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
    let result = runtime.block_on(async {
        if std::env::args().nth(1).as_deref() == Some("deploy") { deploy().await } else { run().await }
    });
    if let Err(err) = result {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod live_tests {
    /// Fetches the real setlist site and Supabase (read-only):
    ///   cargo test live -- --ignored --nocapture
    #[tokio::test(flavor = "current_thread")]
    #[ignore]
    async fn live_fetches() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let bands = crate::setlists::get_bands().await.unwrap();
        for band in bands.iter() {
            let shows = crate::setlists::get_setlists(&band.slug).await.unwrap();
            let recognised = shows.iter().flat_map(|s| s.canon_songs()).count();
            println!("{}: {} shows, {recognised} recognised songs", band.slug, shows.len());
        }
        println!("best recordings: {}", crate::setlists::get_best_recordings().await.len());
        let users = crate::users::get_user_stats().await.unwrap();
        println!("users: {}, attended total {}", users.len(), users.iter().map(|u| u.attended).sum::<u32>());
        let heard = crate::users::get_show_users("1997-10-05").await.unwrap();
        println!("1997-10-05: {:?}", heard.iter().map(|(d, u)| (d, u.listened.len(), u.attended.len())).collect::<Vec<_>>());
    }
}
