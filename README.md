# Discord Server Bot

A feature-rich Spanish-language Discord bot for gaming communities, built with discord.py. This bot provides music playback, user progression systems, interactive role management, and game-specific utilities.

## Features

### Music System

- YouTube/audio playback via `yt-dlp` and FFmpeg
- Queue management with skip, pause, resume, and stop controls
- Support for URLs and search queries
- Commands: `/join`, `/leave`, `/play`, `/pause`, `/resume`, `/skip`, `/stop`, `/queue`

### XP & Leveling System

- Track user activity with experience points
- Voice chat participation rewards (5 XP per minute)
- Manual XP claim with cooldown (`/claim`)
- SQLite persistence for stats across restarts
- Commands: `/claim`, `/rank`, `/top`, `/mystats`, `/stats` (owner only)

### Interactive Role Management

- Self-service role selector with dropdown menu
- Game roles: LoL, Valorant, Minecraft, Steam, Gamer
- Automatic "Miembro" role assignment when rules accepted + game role selected
- Welcome flow with rules acceptance button

### Game Commands

- **League of Legends**: Random champion picker (`/lol_champion`)
- **Valorant**: Random team generator from voice channel (`/valorant_team`)
- **Minecraft**: Random seed generator with tips (`/minecraft_seed`)
- **Steam**: Profile link builder (`/steam_whois`)

### Seasonal Themes

- Automatic emoji updates for categories based on current month
- Manual theme application with `/theme_now`
- Seasonal emojis: ❄️ (Jan), ❤️ (Feb), 🌸 (Mar), 🌼 (Apr), 🌿 (May), 🌞 (Jun), 🏖️ (Jul), 🎆 (Aug), 🍂 (Sep), 🎃 (Oct), 🦃 (Nov), 🎄 (Dec)

### Server Setup

- Automated server structure creation (`/setup`)
- Creates categories: Bienvenida, Zona Gamer, Música, LoL, Privados, Off-topic
- Permission management (gatekeeping system)
- Permanent invite generation
- League of Legends themed voice channels with user limits

## Requirements

### System Requirements

- Python 3.10 or higher
- FFmpeg (must be in system PATH)
- libopus (for voice support)

### Python Dependencies

```bash
discord.py
PyNaCl
yt-dlp
python-dotenv
```

## Installation

### Local Setup

1. **Clone the repository**

```bash
git clone https://github.com/Skpow1234/DiscordServerBotJuanCDA
cd DiscordServerBot
```

2.**Install Python dependencies**

```bash
pip install -r requirements.txt
```

3.**Install FFmpeg**

**Windows**: Download from [ffmpeg.org](https://ffmpeg.org/download.html) and add to PATH
**macOS**: `brew install ffmpeg`
**Linux**: `sudo apt-get install ffmpeg libopus0`

4.**Create `.env` file**

```env
DISCORD_TOKEN=your_discord_bot_token_here
OWNER_ID=your_discord_user_id
ENABLE_MESSAGE_XP=0
```

5.**Run the bot**

```bash
python bot.py
```
