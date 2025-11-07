# bot.py
"""
Discord bot optimizado para servidores de amigos con funcionalidades únicas.

ESTE BOT SE ENFOCA EN:
- Sistema de niveles/XP personalizado (voz + claim manual)
- Comandos únicos de juegos (LoL, Valorant, Minecraft, Steam)
- Temas de temporada automáticos
- Estadísticas avanzadas del servidor

FUNCIONES DELEGADAS A BOTS EXTERNOS (24/7 gratis):
- Música → Hydra/Green-bot
- Autoroles → Carl-bot
- Bienvenida/Invitaciones → Invite Tracker
- Logs/Moderación → Carl-bot

Requisitos (Python 3.10+):
    pip install -U discord.py python-dotenv

Config (.env):
- DISCORD_TOKEN="..."
- OWNER_ID="123456789012345678"
- ENABLE_MESSAGE_XP="0"

Comando útil: /botconfig - Muestra configuración lista para copiar/pegar para bots externos
"""

from __future__ import annotations
import os
import time
import random
import asyncio
import sqlite3
from typing import Dict, Optional, Tuple

import discord
from discord import app_commands
from discord.ext import commands, tasks
from dotenv import load_dotenv

# --------------------------- CONFIGURACIÓN BÁSICA --------------------------- #
load_dotenv()
TOKEN = os.getenv("DISCORD_TOKEN")
OWNER_ID = int(os.getenv("OWNER_ID", "0") or 0)
ENABLE_MESSAGE_XP = os.getenv("ENABLE_MESSAGE_XP", "0") == "1"

INTENTS = discord.Intents.default()
INTENTS.guilds = True
INTENTS.voice_states = True
INTENTS.members = False
INTENTS.message_content = ENABLE_MESSAGE_XP

DB_PATH = os.getenv("DB_PATH", "guild_data.sqlite3")

# --------------------------- PERSISTENCIA (SQLite) -------------------------- #

def db_connect():
    con = sqlite3.connect(DB_PATH)
    con.execute(
        """
        CREATE TABLE IF NOT EXISTS user_stats (
            guild_id INTEGER,
            user_id  INTEGER,
            xp       INTEGER DEFAULT 0,
            level    INTEGER DEFAULT 1,
            voice_seconds INTEGER DEFAULT 0,
            last_claim_ts INTEGER DEFAULT 0,
            PRIMARY KEY (guild_id, user_id)
        );
        """
    )
    return con

DB = db_connect()

XP_PER_MIN_VOICE = 5
XP_CLAIM_AMOUNT = 15
CLAIM_COOLDOWN_SEC = 300  # 5 min


def get_stats(guild_id: int, user_id: int):
    cur = DB.execute("SELECT xp, level, voice_seconds, last_claim_ts FROM user_stats WHERE guild_id=? AND user_id=?", (guild_id, user_id))
    row = cur.fetchone()
    if not row:
        DB.execute("INSERT OR IGNORE INTO user_stats (guild_id, user_id) VALUES (?,?)", (guild_id, user_id))
        DB.commit()
        return 0, 1, 0, 0
    return row


def set_stats(guild_id: int, user_id: int, xp: int, level: int, voice_seconds: int, last_claim_ts: int):
    DB.execute(
        "REPLACE INTO user_stats(guild_id,user_id,xp,level,voice_seconds,last_claim_ts) VALUES (?,?,?,?,?,?)",
        (guild_id, user_id, xp, level, voice_seconds, last_claim_ts),
    )
    DB.commit()


def add_xp(guild_id: int, user_id: int, amount: int) -> Tuple[int, int]:
    xp, level, vs, lt = get_stats(guild_id, user_id)
    xp += max(0, amount)
    while xp >= level * 100:
        xp -= level * 100
        level += 1
    set_stats(guild_id, user_id, xp, level, vs, lt)
    return xp, level


def add_voice_seconds(guild_id: int, user_id: int, seconds: int):
    xp, level, vs, lt = get_stats(guild_id, user_id)
    vs += max(0, seconds)
    add = (seconds // 60) * XP_PER_MIN_VOICE
    xp += add
    while xp >= level * 100:
        xp -= level * 100
        level += 1
    set_stats(guild_id, user_id, xp, level, vs, lt)

# --------------------------- BOT CORE --------------------------------------- #

class Bot(commands.Bot):
    def __init__(self):
        super().__init__(command_prefix=commands.when_mentioned_or("!"), intents=INTENTS)
        self.voice_join_ts: Dict[Tuple[int, int], int] = {}

    async def setup_hook(self) -> None:
        # Registrar comandos
        self.tree.add_command(botconfig)
        self.tree.add_command(setup)
        # XP & Stats
        self.tree.add_command(claim)
        self.tree.add_command(rank)
        self.tree.add_command(top)
        self.tree.add_command(mystats)
        self.tree.add_command(stats)
        # Juegos
        self.tree.add_command(lol_champion)
        self.tree.add_command(valorant_team)
        self.tree.add_command(minecraft_seed)
        self.tree.add_command(steam_whois)
        # Temas
        self.tree.add_command(theme_now)

        seasonal_theme_task.start()
        await self.tree.sync()

bot = Bot()

# --------------------------- CONFIGURACIÓN DE BOTS EXTERNOS ----------------- #

@app_commands.command(name="botconfig", description="Muestra configuración para bots externos (Hydra, Carl-bot, etc.)")
@app_commands.default_permissions(administrator=True)
async def botconfig(interaction: discord.Interaction):
    """Proporciona comandos listos para configurar bots externos"""
    
    embed = discord.Embed(
        title="🤖 Configuración de Bots Externos",
        description="Usa estos bots gratuitos 24/7 para funciones comunes:",
        color=discord.Color.blue()
    )
    
    # HYDRA - Música
    embed.add_field(
        name="🎵 HYDRA - Sistema de Música",
        value=(
            "**Invitar**: https://hydra.bot/invite\n"
            "**Setup**: El bot funciona automáticamente\n"
            "```\n"
            "/play <canción> - Reproduce música\n"
            "/skip - Salta canción\n"
            "/queue - Ver cola\n"
            "/pause - Pausar\n"
            "/resume - Reanudar\n"
            "/stop - Detener\n"
            "```"
        ),
        inline=False
    )
    
    # CARL-BOT - Autoroles
    embed.add_field(
        name="🎭 CARL-BOT - Autoroles y Bienvenida",
        value=(
            "**Invitar**: https://carl.gg/\n"
            "**Setup Autoroles**:\n"
            "```\n"
            "1. Ve a: https://carl.gg/dashboard\n"
            "2. Selecciona tu servidor\n"
            "3. Click en 'Reaction Roles'\n"
            "4. Click 'Create new reaction role'\n"
            "5. Elige el canal (#roles)\n"
            "6. Añade roles: LoL 🧙, Valorant 🎯, Minecraft ⛏️, Steam 🕹️\n"
            "7. Elige 'Multiple roles' y 'Send new message'\n"
            "```\n"
            "**Mensaje sugerido**:\n"
            "`Elige tus roles de juego:`"
        ),
        inline=False
    )
    
    # CARL-BOT - Bienvenida
    embed.add_field(
        name="👋 CARL-BOT - Sistema de Bienvenida",
        value=(
            "**Setup**:\n"
            "```\n"
            "1. Dashboard: https://carl.gg/dashboard\n"
            "2. Click 'Welcome message'\n"
            "3. Activa 'Welcome message'\n"
            "4. Canal: #bienvenida\n"
            "5. Mensaje: ¡Bienvenido {user}! Lee #reglas y elige roles en #roles\n"
            "6. Guarda cambios\n"
            "```"
        ),
        inline=False
    )
    
    # INVITE TRACKER
    embed.add_field(
        name="📊 INVITE TRACKER - Tracking de Invitaciones",
        value=(
            "**Invitar**: https://invitetracker.gg/\n"
            "**Setup**:\n"
            "```\n"
            "1. Dashboard: https://invitetracker.gg/manage\n"
            "2. Selecciona servidor\n"
            "3. Join Messages → Canal #bienvenida\n"
            "4. Mensaje: {user} se unió! Invitado por {inviter} ({invites} invitaciones)\n"
            "5. Leave Messages → mismo canal\n"
            "6. Mensaje: {user} abandonó el servidor\n"
            "```"
        ),
        inline=False
    )
    
    # Alternativas
    embed.add_field(
        name="🔄 Alternativas",
        value=(
            "**Música**: Green-bot (https://green-bot.app/)\n"
            "**Autoroles**: YAGPDB (https://yagpdb.xyz/)\n"
            "**Niveles**: MEE6 (https://mee6.xyz/) - Si quieres reemplazar el sistema custom"
        ),
        inline=False
    )
    
    embed.set_footer(text="💡 Estos bots son gratuitos, están 24/7 online y no requieren hosting")
    
    await interaction.response.send_message(embed=embed, ephemeral=True)

# --------------------------- CONFIGURACIÓN SERVIDOR ------------------------- #

@app_commands.command(name="setup", description="Crea estructura básica del servidor")
@app_commands.default_permissions(administrator=True)
async def setup(interaction: discord.Interaction):
    guild = interaction.guild
    assert guild is not None

    try:
        if not interaction.response.is_done():
            await interaction.response.defer(thinking=True, ephemeral=True)
    except discord.InteractionResponded:
        pass

    # Verificar permisos
    me: discord.Member = guild.me
    bot_perms = me.guild_permissions
    missing = []
    if not bot_perms.manage_roles:
        missing.append("Manage Roles")
    if not bot_perms.manage_channels:
        missing.append("Manage Channels")
    if missing:
        return await interaction.followup.send(
            f"❌ Faltan permisos: {', '.join(missing)}\nActívalos en el rol del bot.",
            ephemeral=True,
        )

    # Roles base
    roles_spec = [
        ("Admin", discord.Colour.red()),
        ("Moderador", discord.Colour.blue()),
        ("Miembro", discord.Colour.green()),
        ("Gamer", discord.Colour.blurple()),
        ("LoL", discord.Colour.from_rgb(33,150,243)),
        ("Valorant", discord.Colour.from_rgb(244,67,54)),
        ("Minecraft", discord.Colour.from_rgb(76,175,80)),
        ("Steam", discord.Colour.from_rgb(84,110,122)),
    ]

    existing_roles = {r.name: r for r in guild.roles}
    for name, color in roles_spec:
        if name not in existing_roles:
            try:
                await guild.create_role(name=name, colour=color, reason="Setup inicial")
            except discord.Forbidden:
                await interaction.followup.send(f"⚠️ No pude crear el rol **{name}**", ephemeral=True)

    # Categorías y canales
    async def ensure_category(name: str) -> discord.CategoryChannel:
        cat = discord.utils.get(guild.categories, name=name)
        return cat or await guild.create_category(name)

    async def ensure_text(cat: discord.CategoryChannel, name: str) -> discord.TextChannel:
        ch = discord.utils.get(cat.text_channels, name=name)
        return ch or await guild.create_text_channel(name=name, category=cat)

    async def ensure_voice(cat: discord.CategoryChannel, name: str, user_limit: Optional[int] = None) -> discord.VoiceChannel:
        ch = discord.utils.get(cat.voice_channels, name=name)
        if ch:
            return ch
        return await guild.create_voice_channel(name=name, user_limit=user_limit, category=cat)

    # Estructura del servidor
    zona = {
        "Bienvenida": [
            ("text", "bienvenida"), ("text", "reglas"), ("text", "roles")
        ],
        "Zona Gamer": [
            ("text", "chat-gamer"), ("text", "clips-y-momentos"),
            ("voice", "Sala 1", None), ("voice", "Sala 2", None), 
            ("voice", "Duo", 2), ("voice", "Squad", 4)
        ],
        "LoL": [
            ("voice", "solo-q", 2), ("voice", "flex", 5), 
            ("voice", "clash", 5), ("voice", "aram", 5), 
            ("voice", "custom", None)
        ],
        "Música": [
            ("text", "comandos-musica"), ("voice", "Sala de Música", None)
        ],
        "Off-topic": [
            ("text", "charlas"), ("text", "memes"), ("text", "random")
        ],
    }

    for cat_name, items in zona.items():
        try:
            cat = await ensure_category(cat_name)
        except discord.Forbidden:
            await interaction.followup.send(f"⚠️ Sin permiso para crear **{cat_name}**", ephemeral=True)
            continue
        
        for kind, name, *opt in items:
            try:
                if kind == "text":
                    await ensure_text(cat, name)
                else:
                    limit = opt[0] if opt else None
                    await ensure_voice(cat, name, user_limit=limit)
            except discord.Forbidden:
                pass

    # Mensaje en #bienvenida
    bienvenida_ch = discord.utils.get(guild.text_channels, name="bienvenida")
    if bienvenida_ch:
        embed = discord.Embed(
            title="👋 ¡Bienvenidos!",
            description=(
                "**Para comenzar:**\n"
                "1️⃣ Lee #reglas\n"
                "2️⃣ Reacciona en #roles para elegir tus juegos\n"
                "3️⃣ ¡Diviértete!\n\n"
                "**Bots configurados:**\n"
                "🎵 Hydra - Música\n"
                "🎭 Carl-bot - Autoroles y logs\n"
                "📊 Invite Tracker - Invitaciones\n"
            ),
            colour=discord.Colour.blurple()
        )
        try:
            await bienvenida_ch.send(embed=embed)
        except:
            pass

    # Mensaje en #comandos-musica
    musica_ch = discord.utils.get(guild.text_channels, name="comandos-musica")
    if musica_ch:
        embed = discord.Embed(
            title="🎵 Sistema de Música - Hydra Bot",
            description=(
                "Invita Hydra: https://hydra.bot/invite\n\n"
                "**Comandos principales:**\n"
                "`/play <canción>` - Reproduce música\n"
                "`/skip` - Salta la canción\n"
                "`/queue` - Ver cola de reproducción\n"
                "`/pause` / `/resume` - Pausar/reanudar\n"
                "`/stop` - Detener completamente\n"
            ),
            colour=discord.Colour.purple()
        )
        try:
            await musica_ch.send(embed=embed)
        except:
            pass

    await interaction.followup.send(
        "✅ Estructura creada!\n\n"
        "**Próximos pasos:**\n"
        "1. Usa `/botconfig` para ver la configuración de bots externos\n"
        "2. Invita y configura: Hydra (música), Carl-bot (autoroles), Invite Tracker\n"
        "3. Este bot maneja: XP/niveles, comandos de juegos, temas de temporada",
        ephemeral=True
    )

# --------------------------- XP & STATS ------------------------------------- #

@app_commands.command(name="claim", description="Reclama XP (cooldown 5 min)")
async def claim(interaction: discord.Interaction):
    guild = interaction.guild
    user = interaction.user
    assert guild and isinstance(user, discord.Member)
    xp, lvl, vs, last = get_stats(guild.id, user.id)
    now = int(time.time())
    if now - last < CLAIM_COOLDOWN_SEC:
        rem = CLAIM_COOLDOWN_SEC - (now - last)
        return await interaction.response.send_message(f"⏳ Espera {rem}s para volver a reclamar.", ephemeral=True)
    xp, lvl = add_xp(guild.id, user.id, XP_CLAIM_AMOUNT)
    _, _, vs2, _ = get_stats(guild.id, user.id)
    set_stats(guild.id, user.id, xp, lvl, vs2, now)
    await interaction.response.send_message(f"✅ Reclamaste {XP_CLAIM_AMOUNT} XP. Nivel actual: **{lvl}** (XP {xp}/{lvl*100}).", ephemeral=True)

@app_commands.command(name="rank", description="Muestra tu nivel y XP")
async def rank(interaction: discord.Interaction):
    guild = interaction.guild
    user = interaction.user
    assert guild and isinstance(user, discord.Member)
    xp, lvl, vs, _ = get_stats(guild.id, user.id)
    mins = vs // 60
    await interaction.response.send_message(f"📈 {user.display_name}: Nivel **{lvl}** · XP {xp}/{lvl*100} · Voz {mins} min", ephemeral=True)

@app_commands.command(name="top", description="Top 10 por nivel/XP")
async def top(interaction: discord.Interaction):
    guild = interaction.guild
    assert guild
    cur = DB.execute("SELECT user_id, level, xp, voice_seconds FROM user_stats WHERE guild_id=? ORDER BY level DESC, xp DESC LIMIT 10", (guild.id,))
    rows = cur.fetchall()
    if not rows:
        return await interaction.response.send_message("Sin datos aún.")
    lines = ["🏆 **Top jugadores**\n"]
    for i, (uid, lvl, xp, vs) in enumerate(rows, start=1):
        m = guild.get_member(uid)
        name = m.display_name if m else f"<@{uid}>"
        lines.append(f"{i}. {name} — Nivel {lvl} (XP {xp}/{lvl*100}), Voz {vs//60} min\n")
    await interaction.response.send_message("".join(lines))

@app_commands.command(name="mystats", description="Tus estadísticas personales")
async def mystats(interaction: discord.Interaction):
    guild = interaction.guild
    user = interaction.user
    assert guild and isinstance(user, discord.Member)
    xp, lvl, vs, _ = get_stats(guild.id, user.id)
    await interaction.response.send_message(f"🧾 **{user.display_name}** — Nivel {lvl}, XP {xp}/{lvl*100}, Voz {vs//60} min", ephemeral=True)

@app_commands.command(name="stats", description="Estadísticas del servidor (solo dueño)")
async def stats(interaction: discord.Interaction):
    if interaction.user.id != OWNER_ID:
        return await interaction.response.send_message("No autorizado.", ephemeral=True)
    guild = interaction.guild
    assert guild
    cur = DB.execute("SELECT COUNT(*), SUM(voice_seconds) FROM user_stats WHERE guild_id=?", (guild.id,))
    total_users, total_voice = cur.fetchone()
    cur = DB.execute("SELECT user_id, voice_seconds FROM user_stats WHERE guild_id=? ORDER BY voice_seconds DESC LIMIT 5", (guild.id,))
    top_voice = cur.fetchall()
    lines = ["📊 **Stats del servidor**\n", f"Usuarios con registro: {total_users}\n", f"Total voz: {total_voice//60 if total_voice else 0} min\n", "Top voz:\n"]
    for uid, vs in top_voice:
        m = guild.get_member(uid)
        name = m.display_name if m else f"<@{uid}>"
        lines.append(f"• {name}: {vs//60} min\n")
    await interaction.response.send_message("".join(lines), ephemeral=True)

# --------------------------- TRACKING DE VOZ -------------------------------- #

@bot.event
async def on_voice_state_update(member: discord.Member, before: discord.VoiceState, after: discord.VoiceState):
    gid = member.guild.id
    key = (gid, member.id)
    now = int(time.time())
    
    if not before.channel and after.channel:
        bot.voice_join_ts[key] = now
    
    if before.channel and not after.channel:
        start = bot.voice_join_ts.pop(key, None)
        if start:
            add_voice_seconds(gid, member.id, now - start)
    
    if before.channel and after.channel and before.channel.id != after.channel.id:
        start = bot.voice_join_ts.get(key)
        if start:
            add_voice_seconds(gid, member.id, now - start)
        bot.voice_join_ts[key] = now

# --------------------------- COMANDOS DE JUEGO ------------------------------ #

LOL_CHAMPIONS = [
    "Aatrox", "Ahri", "Akali", "Akshan", "Alistar", "Ambessa", "Amumu", "Anivia", "Annie", "Aphelios",
    "Ashe", "Aurelion Sol", "Aurora", "Azir", "Bard", "Bel'Veth", "Blitzcrank", "Brand", "Braum",
    "Briar", "Caitlyn", "Camille", "Cassiopeia", "Cho'Gath", "Corki", "Darius", "Diana", "Dr.Mundo", 
    "Draven", "Ekko", "Elise", "Evelynn", "Ezreal", "Fiddlesticks", "Fiora", "Fizz", "Galio", 
    "Gangplank", "Garen", "Gnar", "Gragas", "Graves", "Gwen", "Hecarim", "Heimerdinger", "Hwei", 
    "Illaoi", "Irelia", "Ivern", "Janna", "Jarvan IV", "Jax", "Jayce", "Jhin", "Jinx", "K'Sante", 
    "Kai'Sa", "Kalista", "Karma", "Karthus", "Kassadin", "Katarina", "Kayle", "Kayn", "Kennen", 
    "Kha'Zix", "Kindred", "Kled", "Kog'Maw", "LeBlanc", "Lee Sin", "Leona", "Lillia", "Lissandra", 
    "Lucian", "Lulu", "Lux", "Malphite", "Malzahar", "Maokai", "Master Yi", "Mel", "Milio", 
    "Miss Fortune", "Mordekaiser", "Morgana", "Naafiri", "Nami", "Nasus", "Nautilus", "Neeko", 
    "Nidalee", "Nilah", "Nocturne", "Nunu & Willump", "Olaf", "Orianna", "Ornn", "Pantheon", 
    "Poppy", "Pyke", "Qiyana", "Quinn", "Rakan", "Rammus", "Rek'Sai", "Rell", "Renata Glasc", 
    "Renekton", "Rengar", "Riven", "Rumble", "Ryze", "Samira", "Sejuani", "Senna", "Seraphine", 
    "Sett", "Shaco", "Shen", "Shyvana", "Singed", "Sion", "Sivir", "Skarner", "Smolder", "Sona", 
    "Soraka", "Swain", "Sylas", "Syndra", "Tahm Kench", "Taliyah", "Talon", "Taric", "Teemo", 
    "Thresh", "Tristana", "Trundle", "Tryndamere", "Twisted Fate", "Twitch", "Udyr", "Urgot", 
    "Varus", "Vayne", "Veigar", "Vel'Koz", "Vex", "Vi", "Viego", "Viktor", "Vladimir", "Volibear", 
    "Warwick", "Wukong", "Xayah", "Xerath", "Xin Zhao", "Yasuo", "Yone", "Yorick", "Yunara", 
    "Yuumi", "Zac", "Zed", "Zeri", "Ziggs", "Zilean", "Zoe", "Zyra",
]

@app_commands.command(name="lol_champion", description="Te sugiere un campeón aleatorio de LoL")
async def lol_champion(interaction: discord.Interaction):
    champ = random.choice(LOL_CHAMPIONS)
    await interaction.response.send_message(f"🧙 Tu pick sorpresa: **{champ}**. ¡GLHF!")

@app_commands.command(name="valorant_team", description="Forma equipo aleatorio desde tu canal de voz")
@app_commands.describe(size="Tamaño del equipo (por defecto 5)")
async def valorant_team(interaction: discord.Interaction, size: int = 5):
    member = interaction.user
    if not isinstance(member, discord.Member) or not member.voice or not member.voice.channel:
        return await interaction.response.send_message("Debes estar en un canal de voz.", ephemeral=True)
    players = [m for m in member.voice.channel.members if not m.bot]
    random.shuffle(players)
    team = players[:max(1, min(size, len(players)))]
    names = ", ".join(m.display_name for m in team) if team else "(nadie)"
    await interaction.response.send_message(f"🎯 Equipo: {names}")

@app_commands.command(name="minecraft_seed", description="Genera una seed aleatoria para Minecraft")
async def minecraft_seed(interaction: discord.Interaction):
    seed = random.randint(-2**31, 2**31-1)
    tips = [
        "Explora aldeas cercanas para botín rápido.",
        "Marca el spawn con antorchas.",
        "Un cubo de agua salva caídas.",
    ]
    await interaction.response.send_message(f"⛏️ Seed sugerida: **{seed}**\nTip: {random.choice(tips)}")

@app_commands.command(name="steam_whois", description="Construye el enlace al perfil de Steam desde vanity name o ID")
@app_commands.describe(name="Vanity o SteamID")
async def steam_whois(interaction: discord.Interaction, name: str):
    if name.isdigit():
        url = f"https://steamcommunity.com/profiles/{name}"
    else:
        url = f"https://steamcommunity.com/id/{name}"
    await interaction.response.send_message(f"🕹️ Perfil: {url}")

# --------------------------- TEMAS POR TEMPORADA ---------------------------- #

SEASON_EMOJI_BY_MONTH = {
    1: "❄️", 2: "❤️", 3: "🌸", 4: "🌼", 5: "🌿", 6: "🌞",
    7: "🏖️", 8: "🎆", 9: "🍂", 10: "🎃", 11: "🦃", 12: "🎄",
}
CATEGORIES_FOR_THEME = ["Bienvenida","Zona Gamer","Música","LoL","Off-topic"]

@tasks.loop(hours=12)
async def seasonal_theme_task():
    await bot.wait_until_ready()
    emoji = SEASON_EMOJI_BY_MONTH.get(discord.utils.utcnow().month, "✨")
    for guild in bot.guilds:
        for cat in guild.categories:
            if cat.name.replace(" ", "") in [c.replace(" ", "") for c in CATEGORIES_FOR_THEME]:
                base = cat.name
                for e in SEASON_EMOJI_BY_MONTH.values():
                    base = base.replace(f" {e}", "").replace(e, "")
                new_name = f"{base} {emoji}"
                if new_name != cat.name:
                    try:
                        await cat.edit(name=new_name, reason="Tema de temporada")
                    except discord.Forbidden:
                        pass

@app_commands.command(name="theme_now", description="Aplica el tema de temporada inmediatamente")
@app_commands.default_permissions(manage_guild=True)
async def theme_now(interaction: discord.Interaction):
    await interaction.response.defer(ephemeral=True)
    await seasonal_theme_task()
    await interaction.followup.send("🎨 Tema aplicado.", ephemeral=True)

# --------------------------- XP POR MENSAJES (opcional) --------------------- #

@bot.event
async def on_message(message: discord.Message):
    if message.author.bot:
        return
    if ENABLE_MESSAGE_XP and message.guild:
        now = int(time.time())
        last = getattr(bot, "_last_msg", {}).get(message.author.id, 0)
        if now - last >= 5:
            add_xp(message.guild.id, message.author.id, 1)
            if not hasattr(bot, "_last_msg"):
                bot._last_msg = {}
            bot._last_msg[message.author.id] = now
    await bot.process_commands(message)

# --------------------------- PRESENCIA & READY ------------------------------ #

@bot.event
async def on_ready():
    print(f"✅ Conectado como {bot.user} (ID: {bot.user.id})")
    print(f"📊 En {len(bot.guilds)} servidor(es)")
    print(f"🎮 Comandos: /claim, /rank, /lol_champion, /valorant_team, /botconfig")
    try:
        await bot.change_presence(activity=discord.Game(name="/claim XP · /lol_champion · /botconfig"))
    except Exception:
        pass

if __name__ == "__main__":
    if not TOKEN:
        raise RuntimeError("Falta DISCORD_TOKEN en .env")
    bot.run(TOKEN)
