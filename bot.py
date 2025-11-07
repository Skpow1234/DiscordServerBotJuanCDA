# bot.py
"""
Discord bot para un servidor de amigos: juegos, música y cine.

NOVEDADES:
- Eliminado módulo de **Cine**.
- Mensaje y flujo de **bienvenida chill** + saludo automático con avatar.
- **Reglas** con botón “Acepto” (rol `Aceptó Reglas`).
- **Gateo obligatorio**: solo accede quien tenga `Aceptó Reglas` **y** al menos un rol de juego; entonces obtiene `Miembro`.
- **Privados**: categoría con varios canales privados + comandos `/private_grant` y `/private_revoke`.
- **LoL**: voice canales `solo-q` (2), `flex` (5), `clash` (5), `aram` (5) y `custom` (sin límite).
- **Invitación permanente**: comando `/invite` que genera enlace sin expiración y lo publica en `#bienvenida`.

1) **Autoroles** (selector interactivo) → `/autoroles_setup`
2) **Sistema de niveles/XP** con SQLite → XP por voz + `/claim` (chat), `/rank`, `/top`, `/mystats`
3) **Comandos por juego** → LoL, Valorant, Minecraft, Steam
5) **Estadísticas de voz** solo visibles para el dueño → `/stats` (restringido por OWNER_ID)
6) **Temas por temporada automáticos** (emojis/renombres de categorías) + `/theme_now`

Requisitos (Python 3.10+):
    pip install -U discord.py yt-dlp python-dotenv

Dependencias del sistema:
- FFmpeg instalado y disponible en PATH (para música)

Config (.env):
- DISCORD_TOKEN="..."
- OWNER_ID="123456789012345678"  # Tu ID de usuario de Discord para ver /stats
- ENABLE_MESSAGE_XP="0"           # Pon "1" si activas el intent de message content y quieres XP por mensaje

Permisos sugeridos (OAuth): Manage Roles, Manage Channels, View Channels, Send Messages, Connect, Speak, Use Slash Commands.
"""

from __future__ import annotations
import os
import io
import time
import math
import random
import asyncio
import sqlite3
from dataclasses import dataclass, field
from typing import Deque, Dict, Optional, List, Tuple
from collections import deque, defaultdict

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
INTENTS.members = False  # Evita requerir intent privilegiado; no es necesario para estas funciones
INTENTS.message_content = ENABLE_MESSAGE_XP  # Requiere activar Message Content Intent en el portal si lo pones en 1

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
    return row  # xp, level, voice_seconds, last_claim_ts


def set_stats(guild_id: int, user_id: int, xp: int, level: int, voice_seconds: int, last_claim_ts: int):
    DB.execute(
        "REPLACE INTO user_stats(guild_id,user_id,xp,level,voice_seconds,last_claim_ts) VALUES (?,?,?,?,?,?)",
        (guild_id, user_id, xp, level, voice_seconds, last_claim_ts),
    )
    DB.commit()


def add_xp(guild_id: int, user_id: int, amount: int) -> Tuple[int, int]:
    xp, level, vs, lt = get_stats(guild_id, user_id)
    xp += max(0, amount)
    # Regla simple de nivel: lvl_up en 100 * lvl
    while xp >= level * 100:
        xp -= level * 100
        level += 1
    set_stats(guild_id, user_id, xp, level, vs, lt)
    return xp, level


def add_voice_seconds(guild_id: int, user_id: int, seconds: int):
    xp, level, vs, lt = get_stats(guild_id, user_id)
    vs += max(0, seconds)
    # XP por minutos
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
        # Nota: Bot ya trae un CommandTree integrado (self.tree)
        # desde discord.py 2.x; no necesitamos crear otro.
        # Estado música por servidor
        self.music: Dict[int, "MusicState"] = {}
        # Track de voz (join timestamps)
        self.voice_join_ts: Dict[Tuple[int, int], int] = {}  # (guild_id, user_id) -> ts

    async def setup_hook(self) -> None:
        # Registrar comandos
        self.tree.add_command(setup)
        # Música
        self.tree.add_command(join)
        self.tree.add_command(leave)
        self.tree.add_command(play)
        self.tree.add_command(pause)
        self.tree.add_command(resume)
        self.tree.add_command(skip)
        self.tree.add_command(stop)
        self.tree.add_command(queue)
        # Autoroles
        self.tree.add_command(autoroles_setup)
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

        # Views persistentes (autoroles)
        self.add_view(RoleSelectPersistent())
        seasonal_theme_task.start()
        await self.tree.sync()

bot = Bot()

# --------------------------- UTILIDADES DE AUDIO --------------------------- #
import yt_dlp
from collections import deque

ytdlp_format = {
    "format": "bestaudio/best",
    "quiet": True,
    "no_warnings": True,
    "default_search": "ytsearch",
    "noplaylist": True,
}

@dataclass
class Track:
    title: str
    url: str
    stream_url: str
    requested_by: str

@dataclass
class MusicState:
    voice: Optional[discord.VoiceClient] = None
    queue: Deque[Track] = field(default_factory=deque)
    now_playing: Optional[Track] = None
    skip_event: asyncio.Event = field(default_factory=asyncio.Event)

    def ensure_voice(self) -> bool:
        return self.voice is not None and self.voice.is_connected()

def _extract_info_sync(query: str):
    """Synchronous function to extract info - runs in thread pool"""
    with yt_dlp.YoutubeDL(ytdlp_format) as ydl:
        return ydl.extract_info(query, download=False)

async def resolve_track(query: str, requester: str) -> Track:
    # Run blocking yt-dlp operation in a thread to avoid blocking the event loop
    info = await asyncio.to_thread(_extract_info_sync, query)
    
    if "entries" in info:
        info = info["entries"][0]
    title = info.get("title", "Desconocido")
    webpage_url = info.get("webpage_url") or info.get("url")
    formats = info.get("formats", [])
    stream = next((f for f in formats if f.get("acodec") and f.get("url")), None)
    stream_url = stream.get("url") if stream else info.get("url")
    return Track(title=title, url=webpage_url, stream_url=stream_url, requested_by=requester)

async def start_player(guild_id: int, channel: discord.abc.Messageable):
    state = bot.music[guild_id]
    while True:
        if not state.queue:
            state.now_playing = None
            break
        track = state.queue.popleft()
        state.now_playing = track
        source = discord.FFmpegPCMAudio(track.stream_url, before_options="-reconnect 1 -reconnect_streamed 1 -reconnect_delay_max 5")
        state.voice.play(source)
        await channel.send(f"▶️ Reproduciendo **{track.title}** (por {track.requested_by})")
        while state.voice.is_playing():
            try:
                await asyncio.wait_for(state.skip_event.wait(), timeout=1.0)
                if state.skip_event.is_set():
                    state.skip_event.clear()
                    state.voice.stop()
            except asyncio.TimeoutError:
                pass

# --------------------------- CONFIGURACIÓN SERVIDOR ------------------------- #

class RulesAcceptView(discord.ui.View):
    def __init__(self):
        super().__init__(timeout=None)

    @discord.ui.button(label="Acepto las reglas", style=discord.ButtonStyle.success, custom_id="rules_accept_v1")
    async def accept(self, interaction: discord.Interaction, button: discord.ui.Button):
        assert interaction.guild and isinstance(interaction.user, discord.Member)
        role_ok = discord.utils.get(interaction.guild.roles, name="Aceptó Reglas")
        miembro = discord.utils.get(interaction.guild.roles, name="Miembro")
        if role_ok and role_ok not in interaction.user.roles:
            await interaction.user.add_roles(role_ok, reason="Aceptó reglas")
        # Gateo: si tiene rol de juego + aceptó reglas → Miembro
        if miembro and any(r.name in GAME_ROLE_NAMES for r in interaction.user.roles) and (role_ok in interaction.user.roles if role_ok else False):
            await interaction.user.add_roles(miembro, reason="Gateo cumplido: roles+reglas")
        await interaction.response.send_message("✅ Gracias por aceptar las reglas. Elige tus roles en #roles.", ephemeral=True)

@app_commands.command(name="setup", description="Configura server (bienvenida, reglas, roles, privados, música y LoL)")
@app_commands.default_permissions(administrator=True)
async def setup(interaction: discord.Interaction):
    guild = interaction.guild
    assert guild is not None

    # Defer solo si aún no se respondió esta interacción
    try:
        if not interaction.response.is_done():
            await interaction.response.defer(thinking=True, ephemeral=True)
    except discord.InteractionResponded:
        pass

    # === PRE-CHEQUEO DE PERMISOS DEL BOT ===
    me: discord.Member = guild.me  # tipo: ignore
    bot_perms = me.guild_permissions
    missing = []
    if not bot_perms.manage_roles:
        missing.append("Manage Roles")
    if not bot_perms.manage_channels:
        missing.append("Manage Channels")
    if not bot_perms.view_channel:
        missing.append("View Channels")
    if not bot_perms.send_messages:
        missing.append("Send Messages")
    if missing:
        return await interaction.followup.send(
            "❌ El bot no tiene permisos suficientes: " + ", ".join(missing) +
            "Solución: Ve a **Configuración del servidor → Roles**, abre el rol del bot y activa esos permisos. O reinvita el bot con esos permisos.",
            ephemeral=True,
        )

    # Roles base
    roles_spec: List[Tuple[str, discord.Colour, List[str]]] = [
        ("Admin", discord.Colour.red(), ["administrator"]),
        ("Moderador", discord.Colour.blue(), []),
        ("Miembro", discord.Colour.green(), []),
        ("Aceptó Reglas", discord.Colour.dark_grey(), []),
        ("Privado", discord.Colour.dark_gold(), []),
        ("Gamer", discord.Colour.blurple(), []),
        ("LoL", discord.Colour.from_rgb(33,150,243), []),
        ("Valorant", discord.Colour.from_rgb(244,67,54), []),
        ("Minecraft", discord.Colour.from_rgb(76,175,80), []),
        ("Steam", discord.Colour.from_rgb(84,110,122), []),
        ("Moderador", discord.Colour.blue(), []),
        ("Gamer", discord.Colour.green(), []),
        ("DJ", discord.Colour.orange(), []),
        ("Amigo", discord.Colour.light_grey(), []),
        # Autoroles sugeridos (juegos)
        ("LoL", discord.Colour.from_rgb(33,150,243), []),
        ("Valorant", discord.Colour.from_rgb(244,67,54), []),
        ("Minecraft", discord.Colour.from_rgb(76,175,80), []),
        ("Steam", discord.Colour.from_rgb(84,110,122), []),
    ]

    existing_roles = {r.name: r for r in guild.roles}
    created_roles: Dict[str, discord.Role] = {}
    for name, color, perms in roles_spec:
        if name in existing_roles:
            created_roles[name] = existing_roles[name]
            continue
        permissions = discord.Permissions.none()
        # Solo podemos crear un rol con ADMINISTRATOR si el bot también lo tiene
        want_admin = "administrator" in perms
        if want_admin and bot_perms.administrator:
            permissions.administrator = True
        elif want_admin and not bot_perms.administrator:
            # Creamos el rol sin ADMINISTRATOR y avisamos
            try:
                role = await guild.create_role(name=name, colour=color, permissions=permissions, reason="Setup inicial (sin ADMINISTRATOR, bot no lo tiene)")
                created_roles[name] = role
                await interaction.followup.send(
                    "⚠️ El rol **Admin** se creó **sin** permiso ADMINISTRATOR porque el bot no lo tiene. Puedes editarlo manualmente luego.",
                    ephemeral=True,
                )
                continue
            except discord.Forbidden:
                await interaction.followup.send(
                    f"⚠️ Falta permiso para crear el rol **{name}**. Revisa *Manage Roles* y la jerarquía.",
                    ephemeral=True,
                )
                continue
        try:
            role = await guild.create_role(name=name, colour=color, permissions=permissions, reason="Setup inicial")
            created_roles[name] = role
        except discord.Forbidden:
            await interaction.followup.send(
                f"⚠️ Falta permiso para crear el rol **{name}**. Revisa que el rol del bot tenga *Manage Roles* y esté por encima en la jerarquía.",
                ephemeral=True,
            )
        except discord.HTTPException as e:
            await interaction.followup.send(
                f"⚠️ No pude crear el rol **{name}**: {e}",
                ephemeral=True,
            )

    # Categorías
    async def ensure_category(name: str) -> discord.CategoryChannel:
        cat = discord.utils.get(guild.categories, name=name)
        return cat or await guild.create_category(name)

    zona = {
        "Bienvenida": [
            ("text", "bienvenida"), ("text", "reglas"), ("text", "roles")
        ],
        "Zona Gamer": [
            ("text", "chat-gamer"), ("text", "clips-y-momentos"),
            ("voice", "Sala 1", None), ("voice", "Sala 2", None), ("voice", "Duo", 2), ("voice", "Squad", 4)
        ],
        "Música": [
            ("text", "comandos-musica"), ("voice", "Sala de Música", None)
        ],
        "Off-topic": [
            ("text", "charlas"), ("text", "memes"), ("text", "random")
        ],
    }

    async def ensure_text(cat: discord.CategoryChannel, name: str) -> discord.TextChannel:
        ch = discord.utils.get(cat.text_channels, name=name)
        return ch or await guild.create_text_channel(name=name, category=cat)

    async def ensure_voice(cat: discord.CategoryChannel, name: str, user_limit: Optional[int] = None) -> discord.VoiceChannel:
        ch = discord.utils.get(cat.voice_channels, name=name)
        if ch:
            return ch
        return await guild.create_voice_channel(name=name, user_limit=user_limit, category=cat)

    # Crear categorías y canales con manejo de errores
    for cat_name, items in zona.items():
        try:
            cat = await ensure_category(cat_name)
        except discord.Forbidden:
            await interaction.followup.send(f"⚠️ Sin permiso para crear la categoría **{cat_name}**.", ephemeral=True)
            continue
        for kind, name, *opt in items:
            try:
                if kind == "text":
                    await ensure_text(cat, name)
                else:
                    limit = opt[0] if opt else None
                    await ensure_voice(cat, name, user_limit=limit)
            except discord.Forbidden:
                await interaction.followup.send(f"⚠️ Sin permiso para crear el canal **{name}** en {cat_name}.", ephemeral=True)

    # Publicar autoroles si existe #bienvenida
    ch = discord.utils.get(guild.text_channels, name="bienvenida")
    if ch and bot.user and ch.permissions_for(guild.me).send_messages:  # type: ignore
        await ch.send("Usa el selector para asignarte roles:")
        await ch.send(view=RoleSelectPersistent())

    await interaction.followup.send("✅ Setup completado (con manejo de permisos).", ephemeral=True)
    guild = interaction.guild
    assert guild is not None

    # Defer solo si aún no se respondió esta interacción
    try:
        if not interaction.response.is_done():
            await interaction.response.defer(thinking=True, ephemeral=True)
    except discord.InteractionResponded:
        pass

    # Roles base
    roles_spec: List[Tuple[str, discord.Colour, List[str]]] = [
        ("Admin", discord.Colour.red(), ["administrator"]),
        ("Moderador", discord.Colour.blue(), []),
        ("Gamer", discord.Colour.green(), []),
        ("DJ", discord.Colour.orange(), []),
        ("Amigo", discord.Colour.light_grey(), []),
        # Autoroles sugeridos (juegos)
        ("LoL", discord.Colour.from_rgb(33,150,243), []),
        ("Valorant", discord.Colour.from_rgb(244,67,54), []),
        ("Minecraft", discord.Colour.from_rgb(76,175,80), []),
        ("Steam", discord.Colour.from_rgb(84,110,122), []),
    ]

    existing_roles = {r.name: r for r in guild.roles}
    created_roles: Dict[str, discord.Role] = {}
    for name, color, perms in roles_spec:
        if name in existing_roles:
            created_roles[name] = existing_roles[name]
            continue
        permissions = discord.Permissions.none()
        if "administrator" in perms:
            permissions.administrator = True
        role = await guild.create_role(name=name, colour=color, permissions=permissions, reason="Setup inicial")
        created_roles[name] = role

    # Categorías
    async def ensure_category(name: str) -> discord.CategoryChannel:
        cat = discord.utils.get(guild.categories, name=name)
        return cat or await guild.create_category(name)

    bienvenida = await ensure_category("Bienvenida")
    zona_gamer = await ensure_category("Zona Gamer")
    musica = await ensure_category("Música")
    offtopic = await ensure_category("Off-topic")

    async def ensure_text(cat: discord.CategoryChannel, name: str) -> discord.TextChannel:
        ch = discord.utils.get(cat.text_channels, name=name)
        return ch or await guild.create_text_channel(name=name, category=cat)

    async def ensure_voice(cat: discord.CategoryChannel, name: str, user_limit: Optional[int] = None) -> discord.VoiceChannel:
        ch = discord.utils.get(cat.voice_channels, name=name)
        if ch:
            return ch
        return await guild.create_voice_channel(name=name, user_limit=user_limit, category=cat)

    # Bienvenida
    bienvenida_ch = await ensure_text(bienvenida, "bienvenida")
    reglas_ch = await ensure_text(bienvenida, "reglas")
    roles_ch = await ensure_text(bienvenida, "roles")

    # Mensaje chill de bienvenida
    embed = discord.Embed(title="👋 ¡Bienvenidos!", description=(
        "Este es el espacio de amigos para jugar, escuchar música y pasarla chill."
        "**Para desbloquear el servidor:**"
        "1️⃣ Lee y acepta las reglas en #reglas (botón verde)."
        "2️⃣ Elige al menos un rol de juego en #roles."
        "Luego recibirás el rol **Miembro** y verás el resto de canales."
    ), colour=discord.Colour.blurple())
    await bienvenida_ch.send(embed=embed)

    # Publicar reglas + botón
    reglas_text = (
        "**Reglas básicas**"
        "• Respeto siempre."
        "• Nada de spam/trolleo."
        "• Evita spoilers sin avisar."
        "• Usa los canales adecuados."
        "Pulsa el botón para aceptar y continuar."
    )
    await reglas_ch.send(reglas_text, view=RulesAcceptView())

    # Publicar autoroles
    await roles_ch.send("Elige tus roles de juego:")
    await roles_ch.send(view=RoleSelectPersistent())

    # Música
    await ensure_text(musica, "comandos-musica")
    await ensure_voice(musica, "Sala de Música")

    # LoL
    lol_cat = await ensure_category("LoL")
    await ensure_voice(lol_cat, "solo-q", user_limit=2)
    await ensure_voice(lol_cat, "flex", user_limit=5)
    await ensure_voice(lol_cat, "clash", user_limit=5)
    await ensure_voice(lol_cat, "aram", user_limit=5)
    await ensure_voice(lol_cat, "custom", user_limit=None)

    # Privados
    privados = await ensure_category("Privados")
    for i in range(1, 4):
        await ensure_text(privados, f"privado-{i}")
        await ensure_voice(privados, f"privado-{i}")

    # Gateo de permisos: solo Miembro ve el resto (excepto Bienvenida)
    everyone = guild.default_role
    rol_miembro = created_roles.get("Miembro") or discord.utils.get(guild.roles, name="Miembro")
    for cat in guild.categories:
        if cat.id == bienvenida.id:
            # Bienvenida, reglas, roles visibles a todos
            await cat.set_permissions(everyone, view_channel=True)
            continue
        # En el resto, oculta a everyone y permite a Miembro
        try:
            await cat.set_permissions(everyone, view_channel=False, connect=False)
            if rol_miembro:
                await cat.set_permissions(rol_miembro, view_channel=True, connect=True)
        except discord.Forbidden:
            pass

    # Privados: visibles solo con rol Privado/Admin/Moderador
    rol_priv = created_roles.get("Privado") or discord.utils.get(guild.roles, name="Privado")
    if rol_priv:
        try:
            await privados.set_permissions(rol_priv, view_channel=True, connect=True)
            await privados.set_permissions(everyone, view_channel=False, connect=False)
        except discord.Forbidden:
            pass

    await interaction.followup.send("✅ Setup actualizado: bienvenida, reglas, roles, LoL, privados y gateo listo.", ephemeral=True)

    # Crear e informar invitación permanente
    try:
        invite = await bienvenida_ch.create_invite(max_age=0, max_uses=0, unique=False)
        await bienvenida_ch.send(f"🔗 Invitación permanente: {invite.url}")
    except Exception:
        pass

    return
    await ensure_text(musica, "comandos-musica")
    await ensure_voice(musica, "Sala de Música")

    # Off-topic
    await ensure_text(offtopic, "charlas")
    await ensure_text(offtopic, "memes")
    await ensure_text(offtopic, "random")

    # Mensaje de autoroles (si no existe) en #bienvenida
    await bienvenida_ch.send("Usa el selector para asignarte roles de juegos:")
    await bienvenida_ch.send(view=RoleSelectPersistent())

    await interaction.followup.send("✅ Estructura creada/actualizada + autoroles listos.", ephemeral=True)

# --------------------------- AUTOROLES -------------------------------------- #

GAME_ROLE_NAMES = ["LoL", "Valorant", "Minecraft", "Steam", "Gamer"]

class RoleSelect(discord.ui.Select):
    def __init__(self):
        options = [
            discord.SelectOption(label="LoL", emoji="🧙", description="League of Legends"),
            discord.SelectOption(label="Valorant", emoji="🎯", description="Valorant"),
            discord.SelectOption(label="Minecraft", emoji="⛏️", description="Minecraft"),
            discord.SelectOption(label="Steam", emoji="🕹️", description="Steam"),
            discord.SelectOption(label="Gamer", emoji="🎮", description="Rol general gamer"),
        ]
        super().__init__(placeholder="Elige/quita tus roles de juego", min_values=0, max_values=len(options), options=options, custom_id="role_select_v2")

    async def callback(self, interaction: discord.Interaction):
        assert interaction.guild is not None and isinstance(interaction.user, discord.Member)
        chosen = set(self.values)
        roles_by_name = {r.name: r for r in interaction.guild.roles}
        to_remove = [roles_by_name[n] for n in GAME_ROLE_NAMES if n in roles_by_name and roles_by_name[n] in interaction.user.roles and n not in chosen]
        to_add = [roles_by_name[n] for n in chosen if n in roles_by_name and roles_by_name[n] not in interaction.user.roles]
        if to_remove:
            await interaction.user.remove_roles(*to_remove, reason="Autoroles")
        if to_add:
            await interaction.user.add_roles(*to_add, reason="Autoroles")
        # Gateo: si aceptó reglas y tiene al menos un rol de juego → dar Miembro
        miembro = roles_by_name.get("Miembro")
        acepto = roles_by_name.get("Aceptó Reglas")
        if miembro and acepto and acepto in interaction.user.roles and any(r.name in GAME_ROLE_NAMES for r in interaction.user.roles):
            if miembro not in interaction.user.roles:
                await interaction.user.add_roles(miembro, reason="Gateo cumplido: roles+reglas")
        await interaction.response.send_message("Roles actualizados ✅", ephemeral=True)

class RoleSelectPersistent(discord.ui.View):
    def __init__(self):
        super().__init__(timeout=None)
        self.add_item(RoleSelect())
    (discord.ui.View)
    def __init__(self):
        super().__init__(timeout=None)
        self.add_item(RoleSelect())

@app_commands.command(name="autoroles_setup", description="Publica el selector de autoroles en el canal actual")
@app_commands.default_permissions(manage_roles=True)
async def autoroles_setup(interaction: discord.Interaction):
    await interaction.response.send_message("Autoroles listo.", ephemeral=True)
    await interaction.channel.send(view=RoleSelectPersistent())  # type: ignore

# --------------------------- MÚSICA ----------------------------------------- #

@app_commands.command(name="join", description="El bot se une a tu canal de voz")
async def join(interaction: discord.Interaction):
    member = interaction.user
    if not isinstance(member, discord.Member) or not member.voice or not member.voice.channel:
        return await interaction.response.send_message("Debes estar en un canal de voz.", ephemeral=True)

    guild_id = interaction.guild_id
    if guild_id not in bot.music:
        bot.music[guild_id] = MusicState()
    state = bot.music[guild_id]

    if state.ensure_voice():
        return await interaction.response.send_message("Ya estoy conectado.", ephemeral=True)

    voice = await member.voice.channel.connect()
    state.voice = voice
    await interaction.response.send_message(f"Conectado a **{member.voice.channel.name}**.")

@app_commands.command(name="leave", description="El bot abandona el canal de voz")
async def leave(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or not state.ensure_voice():
        return await interaction.response.send_message("No estoy en un canal de voz.", ephemeral=True)
    
    # Defer immediately to prevent timeout
    await interaction.response.defer(thinking=True)
    
    await state.voice.disconnect(force=True)
    state.voice = None
    state.queue.clear()
    state.now_playing = None
    await interaction.followup.send("Hasta luego 👋")

@app_commands.command(name="play", description="Reproduce una canción por URL o búsqueda (YouTube, etc.)")
@app_commands.describe(query="URL o búsqueda, p. ej.: never gonna give you up")
async def play(interaction: discord.Interaction, query: str):
    try:
        await interaction.response.defer(thinking=True)
    except (discord.NotFound, discord.HTTPException):
        # Interaction expired or already acknowledged
        return
    
    guild = interaction.guild
    if not guild:
        return await interaction.followup.send("Error: no guild.")

    if guild.id not in bot.music:
        bot.music[guild.id] = MusicState()
    state = bot.music[guild.id]

    member = interaction.user  # type: ignore
    if not isinstance(member, discord.Member) or not member.voice or not member.voice.channel:
        return await interaction.followup.send("Debes estar en un canal de voz.")

    if not state.ensure_voice():
        state.voice = await member.voice.channel.connect()

    try:
        track = await resolve_track(query, requester=member.display_name)
    except Exception as e:
        return await interaction.followup.send(f"No pude obtener audio: {e}")

    state.queue.append(track)
    if not state.voice.is_playing() and not state.now_playing:
        asyncio.create_task(start_player(guild.id, interaction.channel))  # type: ignore
        await interaction.followup.send(f"▶️ **{track.title}** añadida y reproduciendo en breve…")
    else:
        await interaction.followup.send(f"➕ Añadida a la cola: **{track.title}**")

@app_commands.command(name="pause", description="Pausa la reproducción")
async def pause(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or not state.ensure_voice():
        return await interaction.response.send_message("No estoy reproduciendo.", ephemeral=True)
    if state.voice.is_playing():
        state.voice.pause()
        return await interaction.response.send_message("⏸️ Pausado")
    await interaction.response.send_message("Ya estaba en pausa.", ephemeral=True)

@app_commands.command(name="resume", description="Reanuda la reproducción")
async def resume(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or not state.ensure_voice():
        return await interaction.response.send_message("No estoy reproduciendo.", ephemeral=True)
    if state.voice.is_paused():
        state.voice.resume()
        return await interaction.response.send_message("▶️ Reanudado")
    await interaction.response.send_message("No estaba en pausa.", ephemeral=True)

@app_commands.command(name="skip", description="Salta la canción actual")
async def skip(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or not state.ensure_voice() or not state.now_playing:
        return await interaction.response.send_message("No hay nada para saltar.", ephemeral=True)
    state.skip_event.set()
    await interaction.response.send_message("⏭️ Skip!")

@app_commands.command(name="stop", description="Detiene y limpia la cola")
async def stop(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or not state.ensure_voice():
        return await interaction.response.send_message("No estoy reproduciendo.", ephemeral=True)
    state.queue.clear()
    state.skip_event.set()
    if state.voice.is_playing() or state.voice.is_paused():
        state.voice.stop()
    state.now_playing = None
    await interaction.response.send_message("⏹️ Detenido y cola limpia")

@app_commands.command(name="queue", description="Muestra la cola de reproducción")
async def queue(interaction: discord.Interaction):
    state = bot.music.get(interaction.guild_id)
    if not state or (not state.now_playing and not state.queue):
        return await interaction.response.send_message("Cola vacía.")
    lines = []
    if state.now_playing:
        lines.append(f"**Reproduciendo:** {state.now_playing.title} (por {state.now_playing.requested_by})")
    if state.queue:
        for i, t in enumerate(list(state.queue)[:15], start=1):
            lines.append(f"{i}. {t.title} — {t.requested_by}")
        if len(state.queue) > 15:
            lines.append(f"… y {len(state.queue) - 15} más")
    await interaction.response.send_message("".join(lines))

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
    # Actualiza last_claim_ts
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
    lines = ["🏆 **Top jugadores**"]
    for i, (uid, lvl, xp, vs) in enumerate(rows, start=1):
        m = guild.get_member(uid)
        name = m.display_name if m else f"<@{uid}>"
        lines.append(f"{i}. {name} — Nivel {lvl} (XP {xp}/{lvl*100}), Voz {vs//60} min")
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
    lines = ["📊 **Stats del servidor**", f"Usuarios con registro: {total_users}", f"Total voz: {total_voice//60 if total_voice else 0} min", "Top voz:"]
    for uid, vs in top_voice:
        m = guild.get_member(uid)
        name = m.display_name if m else f"<@{uid}>"
        lines.append(f"• {name}: {vs//60} min")
    await interaction.response.send_message("".join(lines), ephemeral=True)

# --------------------------- TRACKING DE VOZ -------------------------------- #

@bot.event
async def on_voice_state_update(member: discord.Member, before: discord.VoiceState, after: discord.VoiceState):
    gid = member.guild.id
    key = (gid, member.id)
    now = int(time.time())
    # Entró a voz
    if not before.channel and after.channel:
        bot.voice_join_ts[key] = now
    # Salió de voz o se movió a ninguno
    if before.channel and not after.channel:
        start = bot.voice_join_ts.pop(key, None)
        if start:
            add_voice_seconds(gid, member.id, now - start)
    # Cambio de canal: cerrar periodo y abrir otro
    if before.channel and after.channel and before.channel.id != after.channel.id:
        start = bot.voice_join_ts.get(key)
        if start:
            add_voice_seconds(gid, member.id, now - start)
        bot.voice_join_ts[key] = now

# --------------------------- COMANDOS DE JUEGO ------------------------------ #

LOL_CHAMPIONS = [
        "Aatrox", "Ahri", "Akali", "Akshan", "Alistar", "Ambessa", "Amumu", "Anivia", "Annie", "Aphelios",
    "Ashe", "Aurelion Sol", "Aurora", "Azir", "Bard", "Bel'Veth", "Blitzcrank", "Brand", "Braum",
    "Briar", "Caitlyn", "Camille", "Cassiopeia", "Cho'Gath", "Corki", "Darius", "Diana", "Dr.Mundo", "Draven", "Ekko", "Elise", "Evelynn", "Ezreal", "Fiddlesticks", "Fiora", "Fizz",
    "Galio", "Gangplank", "Garen", "Gnar", "Gragas", "Graves", "Gwen", "Hecarim", "Heimerdinger",
    "Hwei", "Illaoi", "Irelia", "Ivern", "Janna", "Jarvan IV", "Jax", "Jayce", "Jhin", "Jinx",
    "K'Sante", "Kai'Sa", "Kalista", "Karma", "Karthus", "Kassadin", "Katarina", "Kayle", "Kayn",
    "Kennen", "Kha'Zix", "Kindred", "Kled", "Kog'Maw", "LeBlanc", "Lee Sin", "Leona", "Lillia",
    "Lissandra", "Lucian", "Lulu", "Lux", "Malphite", "Malzahar", "Maokai", "Master Yi", "Mel",
    "Milio", "Miss Fortune", "Mordekaiser", "Morgana", "Naafiri", "Nami", "Nasus", "Nautilus",
    "Neeko", "Nidalee", "Nilah", "Nocturne", "Nunu & Willump", "Olaf", "Orianna", "Ornn",
    "Pantheon", "Poppy", "Pyke", "Qiyana", "Quinn", "Rakan", "Rammus", "Rek'Sai", "Rell", "Renata Glasc", "Renekton", "Rengar", "Riven", "Rumble", "Ryze", "Samira", "Sejuani", "Senna",
    "Seraphine", "Sett", "Shaco", "Shen", "Shyvana", "Singed", "Sion", "Sivir", "Skarner",
    "Smolder", "Sona", "Soraka", "Swain", "Sylas", "Syndra", "Tahm Kench", "Taliyah", "Talon",
    "Taric", "Teemo", "Thresh", "Tristana", "Trundle", "Tryndamere", "Twisted Fate", "Twitch",
    "Udyr", "Urgot", "Varus", "Vayne", "Veigar", "Vel'Koz", "Vex", "Vi", "Viego", "Viktor",
    "Vladimir", "Volibear", "Warwick", "Wukong", "Xayah", "Xerath", "Xin Zhao", "Yasuo", "Yone",
    "Yorick", "Yunara", "Yuumi", "Zac", "Zed", "Zeri", "Ziggs", "Zilean", "Zoe", "Zyra",
]

@app_commands.command(name="lol_champion", description="Te sugiere un campeón aleatorio de LoL")
async def lol_champion(interaction: discord.Interaction):
    champ = random.choice(LOL_CHAMPIONS)
    await interaction.response.send_message(f"🧙 Tu pick sorpresa: **{champ}**. ¡GLHF! ")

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
    await interaction.response.send_message(f"⛏️ Seed sugerida: **{seed}**Tip: {random.choice(tips)}")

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
CATEGORIES_FOR_THEME = ["Bienvenida","Zona Gamer","Música","Chill","Off-topic"]

@tasks.loop(hours=12)
async def seasonal_theme_task():
    await bot.wait_until_ready()
    emoji = SEASON_EMOJI_BY_MONTH.get(discord.utils.utcnow().month, "✨")
    for guild in bot.guilds:
        for cat in guild.categories:
            if cat.name.replace(" ", "") in [c.replace(" ", "") for c in CATEGORIES_FOR_THEME]:
                base = cat.name
                # remueve emoji anterior si ya tenía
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
    await seasonal_theme_task()  # ejecuta una iteración
    await interaction.followup.send("🎨 Tema aplicado.", ephemeral=True)

# --------------------------- XP POR MENSAJES (opcional) --------------------- #

@bot.event
async def on_message(message: discord.Message):
    if message.author.bot:
        return
    if ENABLE_MESSAGE_XP and message.guild:
        # 1 XP por mensaje (anti-spam básico: cooldown por usuario 5s)
        key = (message.guild.id, message.author.id, getattr(bot, "_last_msg", {}).get(message.author.id, 0))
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
    try:
        await bot.change_presence(activity=discord.Game(name="/play música 🎵 · /rank"))
    except Exception:
        pass

if __name__ == "__main__":
    if not TOKEN:
        raise RuntimeError("Falta DISCORD_TOKEN en .env")
    bot.run(TOKEN)
