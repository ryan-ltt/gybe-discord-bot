# gybe-discord-bot

Discord bot for querying setlists for Godspeed You! Black Emperor and related bands, powered by [gyberecordinghelper.com](https://gyberecordinghelper.com).

## Commands

### `/find`
Find shows containing selected songs. Supports all song finder modes from the web app.

| Option | Description | Default |
|--------|-------------|---------|
| `song1`–`song5` | Songs to search for (autocomplete) | — |
| `mode` | `any` (≥1 match, ranked) or `all` (every song must appear) | `any` |
| `order` | `unordered`, `ordered` (subsequence), or `back-to-back` (consecutive) | `unordered` |
| `recordings_only` | Only show shows with archive.org recordings | false |

### `/songs`
Browse all canonical song names with optional substring search.

### `/setlist`
Look up a show by date (`YYYY-MM-DD`). Optionally select a band (autocomplete).

### `/random`
Get a random show. Optionally restrict to shows with recordings, and select a band (autocomplete).

### `/leaderboard`
Top 10 public gyberecordinghelper.com users by shows attended and by shows listened, the same counts as the site's [users tab](https://gyberecordinghelper.com/#users). Fetched from the site's Supabase and cached for 10 minutes.

### `/heard`
Look up a show by date (`YYYY-MM-DD`) and list the public gyberecordinghelper.com users who have listened to it, then those who attended it.

### `/clueless`
Clueless reaction leaderboards: who received the most, who gave the most, and the most-reacted messages. Choose `This month` (default), `This year` or `All time`. Messages count toward the month they were sent in. Reactions from bots, and on bots' messages, aren't counted.

The bot records Clueless reactions as they happen. To include ones it missed (e.g. while it was offline), run the history scan on your own PC, then commit and push the file it writes (`src/data/clueless-history.json`). The scan is still JavaScript, so it needs [Bun](https://bun.sh) and `bun install`:
```
bun run clueless-history            # messages sent since the last scan
bun run clueless-history --full     # every message (takes many hours)
```
The default scan only reads messages sent after the previous scan's `scannedAt` and keeps the older entries already in the file. It won't pick up new reactions on older messages; use `--full` for that. It only uses the REST API, so the bot can stay online while it runs. The bot merges each new scan into its live stats once, so it doesn't matter whether you deploy first or scan first.

Live stats are saved to `clueless.json` in `DATA_DIR` (default `src/data`). On Railway, mount a volume and set `DATA_DIR` to its path, or stats from after the last scan are lost on each redeploy.

## Setup

The bot is written in Rust ([twilight](https://twilight.rs)) and lives in `rust/`. It uses about 26MB of memory, against about 78MB for the older Bun version. Install Rust from [rustup.rs](https://rustup.rs) first.

1. Create a `.env` file in the repo root with your values:
   ```
   DISCORD_TOKEN=your_bot_token
   CLIENT_ID=your_application_id
   HOME_GUILD_ID=your_server_id
   GUILD_ID=your_server_id  # optional, for faster dev deploys
   ```

2. Register slash commands (from the repo root):
   ```
   cargo run --release --manifest-path rust/Cargo.toml -- deploy
   ```

3. Start the bot:
   ```
   cargo run --release --manifest-path rust/Cargo.toml
   ```

The first build takes a few minutes. The bot logs `[memory]` at startup and every 30 minutes.

## Deploying on Railway

Railway builds the bot from `rust/Dockerfile`. Set these service variables:

| Variable | Value |
|----------|-------|
| `RAILWAY_DOCKERFILE_PATH` | `rust/Dockerfile` |
| `DISCORD_TOKEN` | your bot token |
| `HOME_GUILD_ID` | your server id |
| `DATA_DIR` | the volume's mount path, if you use a volume |

Leave the start command in **Settings** empty; the Dockerfile starts the bot. Optionally, under **Settings**, set the restart policy to **On Failure** and the watch paths to `rust/**` and `src/data/clueless-history.json`, so README and JS changes don't trigger rebuilds.

The first build takes several minutes; later builds reuse the compiled dependencies unless `rust/Cargo.toml` or `rust/Cargo.lock` change.

## Data

The band list is fetched from `https://gyberecordinghelper.com/bands.json` and cached in memory for 6 hours. Setlist data for each band is fetched on demand and cached separately. New bands added to the data source appear automatically in autocomplete with no code changes or redeployment needed.

## Bun version

The original JavaScript bot is still in `src/`, and runs on [Bun](https://bun.sh). It behaves the same and reads and writes the same files (`.env`, `src/data/*.json`), so you can switch between the two. Run only one at a time: both would answer every command and react to the weekly target.

```
bun install
bun run deploy   # register slash commands
bun start
```

To run it on Railway instead, delete the `RAILWAY_DOCKERFILE_PATH` variable, clear any watch paths, and set the start command to `bun --smol src/index.js`.

To compare memory, start one bot, let it settle, and in another terminal run:
```
.\rust\measure-memory.ps1 -Name gybe-bot   # Rust
.\rust\measure-memory.ps1 -Name bun        # Bun
```
