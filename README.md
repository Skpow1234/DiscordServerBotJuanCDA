# Discord Server Bot

Spanish-language Discord bot for a friends' gaming server. It keeps XP, game utilities, seasonal category names, and a one-shot server setup. Music, autoroles, welcome messages, and invite tracking stay on Hydra, Carl-bot, and Invite Tracker.

## Commands

| Command | Who | What |
|---|---|---|
| `/claim` | anyone | 15 XP, 5 minute cooldown |
| `/rank`, `/mystats` | anyone | Level, XP, and voice minutes |
| `/top` | anyone | Top 10 by level |
| `/stats` | `OWNER_ID` | Server totals and top voice users |
| `/lol_champion` | anyone | Random League of Legends champion |
| `/valorant_team` | anyone in voice | Random team from that voice channel |
| `/minecraft_seed` | anyone | Random Java seed and a tip |
| `/steam_whois` | anyone | Steam profile link from a vanity name or ID |
| `/setup` | administrator | Roles, categories, and starter channels |
| `/botconfig` | administrator | Setup notes for Hydra, Carl-bot, and Invite Tracker |
| `/theme_now` | Manage Server | Apply the month's emoji to the main categories |

Voice time is worth 5 XP per full minute of a session. A level costs `level × 100` XP. Stats are stored in SQLite (`guild_data.sqlite3`, or `DB_PATH`). An existing database from the Python bot can be reused.

Categories `Bienvenida`, `Zona Gamer`, `Música`, `LoL`, and `Off-topic` get the month's emoji every 12 hours. December is 🎄.

## Run locally

Rust 1.82 or newer.

```bash
cargo run --release
```

`.env`:

```env
DISCORD_TOKEN=your_discord_bot_token_here
OWNER_ID=your_discord_user_id
ENABLE_MESSAGE_XP=0
```

`ENABLE_MESSAGE_XP=1` also needs the Message Content intent in the Discord developer portal. Leave it at `0` unless you want that.

Invite the bot with the `bot` and `applications.commands` scopes. For `/setup` and `/theme_now`, give it Manage Roles, Manage Channels, and Send Messages.

Slash commands are registered globally on startup. The first registration can take up to an hour to show up in Discord.

## Podman

```bash
podman build -t discord-server-bot -f Containerfile .
podman run -d --name discord-bot --restart=always --env-file .env -v discord-bot-data:/data discord-server-bot
```

The named volume keeps `guild_data.sqlite3` across restarts. Logs: `podman logs -f discord-bot`.
