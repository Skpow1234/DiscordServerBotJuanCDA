use std::collections::HashMap;

use poise::serenity_prelude as serenity;
use rand::Rng;

use crate::champions;
use crate::db::{self, ClaimResult};
use crate::gate;
use crate::moves;
use crate::roles;
use crate::theme;
use crate::util::{self, is_forbidden};
use crate::{Context, Data, Error};

enum ChanSpec {
    Text(&'static str),
    Voice(&'static str, Option<u32>),
}

pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![
        botconfig(),
        setup(),
        claim(),
        rank(),
        top(),
        mystats(),
        stats(),
        lol_champion(),
        valorant_team(),
        minecraft_seed(),
        steam_whois(),
        theme_now(),
        solo_mover(),
        bienvenida(),
        roles_viejos(),
    ]
}

async fn reply_ephemeral(ctx: Context<'_>, content: impl Into<String>) -> Result<(), Error> {
    ctx.send(
        poise::CreateReply::default()
            .content(content)
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

fn display_name_from_member(member: &serenity::Member) -> String {
    member.display_name().to_string()
}

async fn author_display_name(ctx: Context<'_>) -> String {
    if let Some(member) = ctx.author_member().await {
        return display_name_from_member(&member);
    }
    ctx.author().name.clone()
}

fn cached_label(cache: &serenity::Cache, guild_id: serenity::GuildId, user_id: i64) -> String {
    let Ok(raw) = u64::try_from(user_id) else {
        return format!("<@{user_id}>");
    };
    let user_id = serenity::UserId::new(raw);
    if let Some(guild) = cache.guild(guild_id) {
        if let Some(member) = guild.members.get(&user_id) {
            return display_name_from_member(member);
        }
    }
    format!("<@{user_id}>")
}

/// Muestra configuración para bots externos (Hydra, Carl-bot, etc.)
#[poise::command(
    slash_command,
    guild_only,
    default_member_permissions = "ADMINISTRATOR"
)]
async fn botconfig(ctx: Context<'_>) -> Result<(), Error> {
    let embed = serenity::CreateEmbed::new()
        .title("🤖 Configuración de Bots Externos")
        .description("Usa estos bots gratuitos 24/7 para funciones comunes:")
        .colour(serenity::Colour::from_rgb(52, 152, 219))
        .field(
            "🎵 HYDRA - Sistema de Música",
            "\
**Invitar**: https://hydra.bot/invite
**Setup**: El bot funciona automáticamente
```
/play <canción> - Reproduce música
/skip - Salta canción
/queue - Ver cola
/pause - Pausar
/resume - Reanudar
/stop - Detener
```",
            false,
        )
        .field(
            "🎭 CARL-BOT - Autoroles y Bienvenida",
            "\
**Invitar**: https://carl.gg/
**Setup Autoroles**:
```
1. Ve a: https://carl.gg/dashboard
2. Selecciona tu servidor
3. Click en 'Reaction Roles'
4. Click 'Create new reaction role'
5. Elige el canal (#roles)
6. Añade roles: LoL 🧙, Valorant 🎯, Minecraft ⛏️, Steam 🕹️
7. Elige 'Multiple roles' y 'Send new message'
```
**Mensaje sugerido**:
`Elige tus roles de juego:`",
            false,
        )
        .field(
            "👋 CARL-BOT - Sistema de Bienvenida",
            "\
**Setup**:
```
1. Dashboard: https://carl.gg/dashboard
2. Click 'Welcome message'
3. Activa 'Welcome message'
4. Canal: #bienvenida
5. Mensaje: ¡Bienvenido {user}! Lee #reglas y elige roles en #roles
6. Guarda cambios
```",
            false,
        )
        .field(
            "📊 INVITE TRACKER - Tracking de Invitaciones",
            "\
**Invitar**: https://invitetracker.gg/
**Setup**:
```
1. Dashboard: https://invitetracker.gg/manage
2. Selecciona servidor
3. Join Messages → Canal #bienvenida
4. Mensaje: {user} se unió! Invitado por {inviter} ({invites} invitaciones)
5. Leave Messages → mismo canal
6. Mensaje: {user} abandonó el servidor
```",
            false,
        )
        .field(
            "🔄 Alternativas",
            "\
**Música**: Green-bot (https://green-bot.app/)
**Autoroles**: YAGPDB (https://yagpdb.xyz/)
**Niveles**: MEE6 (https://mee6.xyz/) - Si quieres reemplazar el sistema custom",
            false,
        )
        .footer(serenity::CreateEmbedFooter::new(
            "💡 Estos bots son gratuitos, están 24/7 online y no requieren hosting",
        ));

    ctx.send(poise::CreateReply::default().embed(embed).ephemeral(true))
        .await?;
    Ok(())
}

/// Crea estructura básica del servidor
#[poise::command(
    slash_command,
    guild_only,
    default_member_permissions = "ADMINISTRATOR"
)]
async fn setup(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    ctx.defer_ephemeral().await?;

    let http = ctx.http();
    let bot_id = ctx.serenity_context().cache.current_user().id;
    let me = guild_id.member(http, bot_id).await?;
    let Some(perms) = ctx
        .serenity_context()
        .cache
        .guild(guild_id)
        .map(|guild| guild.member_permissions(&me))
    else {
        return reply_ephemeral(
            ctx,
            "El servidor aún no está listo. Espera un momento y usa /setup otra vez.",
        )
        .await;
    };

    let mut missing = Vec::new();
    if !perms.manage_roles() {
        missing.push("Manage Roles");
    }
    if !perms.manage_channels() {
        missing.push("Manage Channels");
    }
    if !missing.is_empty() {
        return reply_ephemeral(
            ctx,
            format!(
                "❌ Faltan permisos: {}\nActívalos en el rol del bot.",
                missing.join(", ")
            ),
        )
        .await;
    }

    let roles = [
        ("Admin", serenity::Colour::from_rgb(231, 76, 60)),
        ("Moderador", serenity::Colour::from_rgb(52, 152, 219)),
        ("Miembro", serenity::Colour::from_rgb(87, 242, 135)),
        ("Gamer", serenity::Colour::from_rgb(88, 101, 242)),
        ("LoL", serenity::Colour::from_rgb(33, 150, 243)),
        ("Valorant", serenity::Colour::from_rgb(244, 67, 54)),
        ("Minecraft", serenity::Colour::from_rgb(76, 175, 80)),
        ("Steam", serenity::Colour::from_rgb(84, 110, 122)),
    ];
    let existing_roles = guild_id.roles(http).await?;
    let mut role_names: std::collections::HashSet<String> = existing_roles
        .values()
        .map(|role| role.name.clone())
        .collect();
    for (name, colour) in roles {
        if role_names.contains(name) {
            continue;
        }
        let builder = serenity::EditRole::new()
            .name(name)
            .colour(colour)
            .audit_log_reason("Setup inicial");
        match guild_id.create_role(http, builder).await {
            Ok(_) => {
                role_names.insert(name.to_string());
            }
            Err(err) if is_forbidden(&err) => {
                reply_ephemeral(ctx, format!("⚠️ No pude crear el rol **{name}**")).await?;
            }
            Err(err) => return Err(err.into()),
        }
    }

    let zones: &[(&str, &[ChanSpec])] = &[
        (
            "Bienvenida",
            &[
                ChanSpec::Text("bienvenida"),
                ChanSpec::Text("reglas"),
                ChanSpec::Text("roles"),
            ],
        ),
        (
            "Zona Gamer",
            &[
                ChanSpec::Text("chat-gamer"),
                ChanSpec::Text("clips-y-momentos"),
                ChanSpec::Voice("Sala 1", None),
                ChanSpec::Voice("Sala 2", None),
                ChanSpec::Voice("Duo", Some(2)),
                ChanSpec::Voice("Squad", Some(4)),
            ],
        ),
        (
            "LoL",
            &[
                ChanSpec::Voice("solo-q", Some(2)),
                ChanSpec::Voice("flex", Some(5)),
                ChanSpec::Voice("clash", Some(5)),
                ChanSpec::Voice("aram", Some(5)),
                ChanSpec::Voice("custom", None),
            ],
        ),
        (
            "Música",
            &[
                ChanSpec::Text("comandos-musica"),
                ChanSpec::Voice("Sala de Música", None),
            ],
        ),
        (
            "Off-topic",
            &[
                ChanSpec::Text("charlas"),
                ChanSpec::Text("memes"),
                ChanSpec::Text("random"),
            ],
        ),
    ];

    let mut channels = guild_id.channels(http).await?;
    for (category_name, specs) in zones {
        let category_id = match ensure_category(http, guild_id, &mut channels, category_name).await
        {
            Ok(id) => id,
            Err(err) if is_forbidden(&err) => {
                reply_ephemeral(
                    ctx,
                    format!("⚠️ Sin permiso para crear **{category_name}**"),
                )
                .await?;
                continue;
            }
            Err(err) => return Err(err.into()),
        };

        for spec in *specs {
            let result = match spec {
                ChanSpec::Text(name) => {
                    ensure_text(http, guild_id, &mut channels, category_id, name).await
                }
                ChanSpec::Voice(name, limit) => {
                    ensure_voice(http, guild_id, &mut channels, category_id, name, *limit).await
                }
            };
            if let Err(err) = result {
                if is_forbidden(&err) {
                    continue;
                }
                return Err(err.into());
            }
        }
    }

    if let Some(channel) = find_text(&channels, "bienvenida") {
        let embed = serenity::CreateEmbed::new()
            .title("👋 ¡Bienvenidos!")
            .description(
                "\
**Para comenzar:**
1️⃣ Lee #reglas
2️⃣ Reacciona en #roles para elegir tus juegos
3️⃣ ¡Diviértete!

**Bots configurados:**
🎵 Hydra - Música
🎭 Carl-bot - Autoroles y logs
📊 Invite Tracker - Invitaciones
",
            )
            .colour(serenity::Colour::from_rgb(88, 101, 242));
        let _ = channel
            .send_message(http, serenity::CreateMessage::new().embed(embed))
            .await;
    }

    if let Some(channel) = find_text(&channels, "comandos-musica") {
        let embed = serenity::CreateEmbed::new()
            .title("🎵 Sistema de Música - Hydra Bot")
            .description(
                "\
Invita Hydra: https://hydra.bot/invite

**Comandos principales:**
`/play <canción>` - Reproduce música
`/skip` - Salta la canción
`/queue` - Ver cola de reproducción
`/pause` / `/resume` - Pausar/reanudar
`/stop` - Detener completamente
",
            )
            .colour(serenity::Colour::from_rgb(155, 89, 182));
        let _ = channel
            .send_message(http, serenity::CreateMessage::new().embed(embed))
            .await;
    }

    reply_ephemeral(
        ctx,
        "\
✅ Estructura creada!

**Próximos pasos:**
1. Usa `/botconfig` para ver la configuración de bots externos
2. Invita y configura: Hydra (música), Carl-bot (autoroles), Invite Tracker
3. Este bot maneja: XP/niveles, comandos de juegos, temas de temporada",
    )
    .await?;
    Ok(())
}

fn find_text<'a>(
    channels: &'a HashMap<serenity::ChannelId, serenity::GuildChannel>,
    name: &str,
) -> Option<&'a serenity::GuildChannel> {
    channels
        .values()
        .find(|channel| channel.kind == serenity::ChannelType::Text && channel.name == name)
}

async fn ensure_category(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    name: &str,
) -> Result<serenity::ChannelId, serenity::Error> {
    let wanted = theme::strip_season(name);
    let wanted_compact: String = wanted.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(channel) = channels.values().find(|channel| {
        channel.kind == serenity::ChannelType::Category
            && theme::strip_season(&channel.name)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                == wanted_compact
    }) {
        return Ok(channel.id);
    }

    let created = guild_id
        .create_channel(
            http,
            serenity::CreateChannel::new(name).kind(serenity::ChannelType::Category),
        )
        .await?;
    let id = created.id;
    channels.insert(id, created);
    Ok(id)
}

async fn ensure_text(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    parent: serenity::ChannelId,
    name: &str,
) -> Result<serenity::ChannelId, serenity::Error> {
    if let Some(channel) = channels.values().find(|channel| {
        channel.kind == serenity::ChannelType::Text
            && channel.parent_id == Some(parent)
            && channel.name == name
    }) {
        return Ok(channel.id);
    }
    let created = guild_id
        .create_channel(
            http,
            serenity::CreateChannel::new(name)
                .kind(serenity::ChannelType::Text)
                .category(parent),
        )
        .await?;
    let id = created.id;
    channels.insert(id, created);
    Ok(id)
}

async fn ensure_voice(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    parent: serenity::ChannelId,
    name: &str,
    user_limit: Option<u32>,
) -> Result<serenity::ChannelId, serenity::Error> {
    if let Some(channel) = channels.values().find(|channel| {
        channel.kind == serenity::ChannelType::Voice
            && channel.parent_id == Some(parent)
            && channel.name == name
    }) {
        return Ok(channel.id);
    }
    let mut builder = serenity::CreateChannel::new(name)
        .kind(serenity::ChannelType::Voice)
        .category(parent);
    if let Some(limit) = user_limit {
        builder = builder.user_limit(limit);
    }
    let created = guild_id.create_channel(http, builder).await?;
    let id = created.id;
    channels.insert(id, created);
    Ok(id)
}

/// Reclama XP (cooldown 5 min)
#[poise::command(slash_command, guild_only)]
async fn claim(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = util::snowflake(ctx.guild_id().expect("guild_only").get());
    let user_id = util::snowflake(ctx.author().id.get());
    let result = {
        let db = util::lock(&ctx.data().db);
        db::claim(&db, guild_id, user_id, util::now_ts())?
    };
    match result {
        ClaimResult::Cooldown(remaining) => {
            reply_ephemeral(
                ctx,
                format!("⏳ Espera {remaining}s para volver a reclamar."),
            )
            .await?;
        }
        ClaimResult::Claimed { xp, level } => {
            reply_ephemeral(
                ctx,
                format!(
                    "✅ Reclamaste {} XP. Nivel actual: **{level}** (XP {xp}/{}).",
                    db::XP_CLAIM_AMOUNT,
                    level * 100
                ),
            )
            .await?;
        }
    }
    Ok(())
}

/// Muestra tu nivel y XP
#[poise::command(slash_command, guild_only)]
async fn rank(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = util::snowflake(ctx.guild_id().expect("guild_only").get());
    let user_id = util::snowflake(ctx.author().id.get());
    let stats = {
        let db = util::lock(&ctx.data().db);
        db::get_stats(&db, guild_id, user_id)?
    };
    let name = author_display_name(ctx).await;
    reply_ephemeral(
        ctx,
        format!(
            "📈 {name}: Nivel **{}** · XP {}/{} · Voz {} min",
            stats.level,
            stats.xp,
            stats.level * 100,
            stats.voice_seconds / 60
        ),
    )
    .await?;
    Ok(())
}

/// Top 10 por nivel/XP
#[poise::command(slash_command, guild_only)]
async fn top(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    let rows = {
        let db = util::lock(&ctx.data().db);
        db::top10(&db, util::snowflake(guild_id.get()))?
    };
    if rows.is_empty() {
        ctx.say("Sin datos aún.").await?;
        return Ok(());
    }
    let mut lines = vec!["🏆 **Top jugadores**\n".to_string()];
    for (index, row) in rows.iter().enumerate() {
        let name = cached_label(&ctx.serenity_context().cache, guild_id, row.user_id);
        lines.push(format!(
            "{}. {name} — Nivel {} (XP {}/{}), Voz {} min\n",
            index + 1,
            row.level,
            row.xp,
            row.level * 100,
            row.voice_seconds / 60
        ));
    }
    ctx.say(lines.concat()).await?;
    Ok(())
}

/// Tus estadísticas personales
#[poise::command(slash_command, guild_only)]
async fn mystats(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = util::snowflake(ctx.guild_id().expect("guild_only").get());
    let user_id = util::snowflake(ctx.author().id.get());
    let stats = {
        let db = util::lock(&ctx.data().db);
        db::get_stats(&db, guild_id, user_id)?
    };
    let name = author_display_name(ctx).await;
    reply_ephemeral(
        ctx,
        format!(
            "🧾 **{name}** — Nivel {}, XP {}/{}, Voz {} min",
            stats.level,
            stats.xp,
            stats.level * 100,
            stats.voice_seconds / 60
        ),
    )
    .await?;
    Ok(())
}

/// Estadísticas del servidor (solo dueño)
#[poise::command(slash_command, guild_only)]
async fn stats(ctx: Context<'_>) -> Result<(), Error> {
    if ctx.author().id.get() != ctx.data().owner_id {
        return reply_ephemeral(ctx, "No autorizado.").await;
    }
    let guild_id = ctx.guild_id().expect("guild_only");
    let stats = {
        let db = util::lock(&ctx.data().db);
        db::server_stats(&db, util::snowflake(guild_id.get()))?
    };
    let mut lines = vec![
        "📊 **Stats del servidor**\n".to_string(),
        format!("Usuarios con registro: {}\n", stats.users),
        format!("Total voz: {} min\n", stats.voice_seconds / 60),
        "Top voz:\n".to_string(),
    ];
    for (user_id, seconds) in stats.top_voice {
        let name = cached_label(&ctx.serenity_context().cache, guild_id, user_id);
        lines.push(format!("• {name}: {} min\n", seconds / 60));
    }
    reply_ephemeral(ctx, lines.concat()).await?;
    Ok(())
}

/// Te sugiere un campeón aleatorio de LoL
#[poise::command(slash_command, guild_only)]
async fn lol_champion(ctx: Context<'_>) -> Result<(), Error> {
    let index = rand::rng().random_range(0..champions::ALL.len());
    let champ = champions::ALL[index];
    ctx.say(format!("🧙 Tu pick sorpresa: **{champ}**. ¡GLHF!"))
        .await?;
    Ok(())
}

fn voice_channel_players(
    cache: &serenity::Cache,
    guild_id: serenity::GuildId,
    author_id: serenity::UserId,
) -> Option<Vec<(serenity::UserId, Option<String>)>> {
    let guild = cache.guild(guild_id)?;
    let channel_id = guild.voice_states.get(&author_id)?.channel_id?;
    let mut players = Vec::new();
    for (user_id, state) in &guild.voice_states {
        if state.channel_id != Some(channel_id) {
            continue;
        }
        let member = state.member.as_ref().or_else(|| guild.members.get(user_id));
        match member {
            Some(member) if member.user.bot => {}
            Some(member) => players.push((*user_id, Some(display_name_from_member(member)))),
            None => players.push((*user_id, None)),
        }
    }
    Some(players)
}

/// Forma equipo aleatorio desde tu canal de voz
#[poise::command(slash_command, guild_only)]
async fn valorant_team(
    ctx: Context<'_>,
    #[description = "Tamaño del equipo (por defecto 5)"] size: Option<i64>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    let size = size.unwrap_or(5);
    let Some(players) =
        voice_channel_players(&ctx.serenity_context().cache, guild_id, ctx.author().id)
    else {
        return reply_ephemeral(ctx, "Debes estar en un canal de voz.").await;
    };

    let http = ctx.http();
    let mut names = Vec::with_capacity(players.len());
    for (user_id, known) in players {
        if let Some(name) = known {
            names.push(name);
            continue;
        }
        match guild_id.member(http, user_id).await {
            Ok(member) if member.user.bot => continue,
            Ok(member) => names.push(display_name_from_member(&member)),
            Err(_) => names.push(format!("<@{user_id}>")),
        }
    }

    let take = if names.is_empty() {
        0
    } else {
        1.max(size.min(names.len() as i64)) as usize
    };
    {
        use rand::seq::SliceRandom;
        names.shuffle(&mut rand::rng());
    }
    names.truncate(take);
    let listed = if names.is_empty() {
        "(nadie)".to_string()
    } else {
        names.join(", ")
    };
    ctx.say(format!("🎯 Equipo: {listed}")).await?;
    Ok(())
}

/// Genera una seed aleatoria para Minecraft
#[poise::command(slash_command, guild_only)]
async fn minecraft_seed(ctx: Context<'_>) -> Result<(), Error> {
    let seed: i32 = rand::rng().random();
    let tips = [
        "Explora aldeas cercanas para botín rápido.",
        "Marca el spawn con antorchas.",
        "Un cubo de agua salva caídas.",
    ];
    let tip = tips[rand::rng().random_range(0..tips.len())];
    ctx.say(format!("⛏️ Seed sugerida: **{seed}**\nTip: {tip}"))
        .await?;
    Ok(())
}

/// Construye el enlace al perfil de Steam desde vanity name o ID
#[poise::command(slash_command, guild_only)]
async fn steam_whois(
    ctx: Context<'_>,
    #[description = "Vanity o SteamID"] name: String,
) -> Result<(), Error> {
    let url = if !name.is_empty() && name.chars().all(|c| c.is_ascii_digit()) {
        format!("https://steamcommunity.com/profiles/{name}")
    } else {
        format!("https://steamcommunity.com/id/{name}")
    };
    ctx.say(format!("🕹️ Perfil: {url}")).await?;
    Ok(())
}

/// Aplica el tema de temporada inmediatamente
#[poise::command(slash_command, guild_only, default_member_permissions = "MANAGE_GUILD")]
async fn theme_now(ctx: Context<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    theme::apply(ctx.serenity_context()).await;
    reply_ephemeral(ctx, "🎨 Tema aplicado.").await?;
    Ok(())
}

/// Deja que solo el dueño pueda mover gente entre canales de voz
#[poise::command(slash_command, guild_only)]
async fn solo_mover(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    ctx.defer_ephemeral().await?;
    let guild = ctx.http().get_guild(guild_id).await?;
    if ctx.author().id != guild.owner_id {
        return reply_ephemeral(ctx, "Solo el dueño del servidor puede usar esto.").await;
    }
    let report = moves::lock_guild(ctx.http(), guild_id, guild.owner_id).await?;
    reply_ephemeral(ctx, moves::report_message(&report)).await?;
    Ok(())
}

/// Publica la bienvenida y cierra los canales hasta que elijan un rol
#[poise::command(slash_command, guild_only)]
async fn bienvenida(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    ctx.defer_ephemeral().await?;
    let guild = ctx.http().get_guild(guild_id).await?;
    if ctx.author().id != guild.owner_id {
        return reply_ephemeral(ctx, "Solo el dueño del servidor puede usar esto.").await;
    }
    let report = gate::apply_with_db(
        ctx.http(),
        &ctx.data().db,
        guild_id,
        ctx.framework().bot_id(),
    )
    .await?;
    reply_ephemeral(ctx, gate::report_message(&report)).await?;
    Ok(())
}

/// Quita permisos de administración de los roles viejos y conserva el nombre
#[poise::command(slash_command, guild_only)]
async fn roles_viejos(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().expect("guild_only");
    ctx.defer_ephemeral().await?;
    let guild = ctx.http().get_guild(guild_id).await?;
    if ctx.author().id != guild.owner_id {
        return reply_ephemeral(ctx, "Solo el dueño del servidor puede usar esto.").await;
    }
    let report = roles::replace_bloated(ctx.http(), guild_id).await?;
    reply_ephemeral(ctx, roles::report_message(&report)).await?;
    Ok(())
}
