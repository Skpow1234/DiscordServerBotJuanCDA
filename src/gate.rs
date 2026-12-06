use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use poise::serenity_prelude as serenity;
use rusqlite::Connection;

use crate::theme;
use crate::util::{self, is_forbidden};
use crate::{db, Error};

const SELECT_ID: &str = "gate:roles";
const ACCEPT_ID: &str = "gate:accept";
const WELCOME_TITLE: &str = "Entra al servidor";

const WELCOME_ALLOW: serenity::Permissions =
    serenity::Permissions::VIEW_CHANNEL.union(serenity::Permissions::READ_MESSAGE_HISTORY);
const WELCOME_DENY: serenity::Permissions = serenity::Permissions::SEND_MESSAGES
    .union(serenity::Permissions::ADD_REACTIONS)
    .union(serenity::Permissions::CREATE_PUBLIC_THREADS)
    .union(serenity::Permissions::CREATE_PRIVATE_THREADS)
    .union(serenity::Permissions::SEND_MESSAGES_IN_THREADS);
const MEMBER_ALLOW: serenity::Permissions = serenity::Permissions::VIEW_CHANNEL
    .union(serenity::Permissions::SEND_MESSAGES)
    .union(serenity::Permissions::READ_MESSAGE_HISTORY)
    .union(serenity::Permissions::ADD_REACTIONS)
    .union(serenity::Permissions::EMBED_LINKS)
    .union(serenity::Permissions::ATTACH_FILES)
    .union(serenity::Permissions::USE_EXTERNAL_EMOJIS)
    .union(serenity::Permissions::CONNECT)
    .union(serenity::Permissions::SPEAK)
    .union(serenity::Permissions::STREAM)
    .union(serenity::Permissions::USE_VAD)
    .union(serenity::Permissions::USE_EMBEDDED_ACTIVITIES);
const BOT_ALLOW: serenity::Permissions = serenity::Permissions::VIEW_CHANNEL
    .union(serenity::Permissions::SEND_MESSAGES)
    .union(serenity::Permissions::READ_MESSAGE_HISTORY)
    .union(serenity::Permissions::EMBED_LINKS)
    .union(serenity::Permissions::ATTACH_FILES)
    .union(serenity::Permissions::ADD_REACTIONS)
    .union(serenity::Permissions::MANAGE_MESSAGES)
    .union(serenity::Permissions::MANAGE_CHANNELS);

struct Interest {
    key: &'static str,
    role: &'static str,
    emoji: &'static str,
    description: &'static str,
    colour: (u8, u8, u8),
}

const INTERESTS: &[Interest] = &[
    Interest {
        key: "lol",
        role: "LoL",
        emoji: "🧙",
        description: "League of Legends",
        colour: (200, 155, 60),
    },
    Interest {
        key: "valorant",
        role: "Valorant",
        emoji: "🎯",
        description: "Valorant",
        colour: (255, 70, 85),
    },
    Interest {
        key: "minecraft",
        role: "Minecraft",
        emoji: "⛏️",
        description: "Minecraft",
        colour: (93, 140, 62),
    },
    Interest {
        key: "steam",
        role: "Steam",
        emoji: "🎮",
        description: "Steam y otros juegos",
        colour: (102, 192, 244),
    },
    Interest {
        key: "programacion",
        role: "Programación",
        emoji: "💻",
        description: "Código y proyectos",
        colour: (59, 165, 93),
    },
    Interest {
        key: "experimentos",
        role: "Experimentos",
        emoji: "🧪",
        description: "Pruebas en el servidor",
        colour: (155, 89, 182),
    },
];

const LAB: &[(&str, &str)] = &[
    (
        "programacion",
        "Código, dudas cortas y lo que estás aprendiendo.",
    ),
    ("ayuda-codigo", "Pega el error y qué ya probaste."),
    ("proyectos", "Lo que estás construyendo."),
    (
        "experimentos",
        "Pruebas del servidor. Avisa qué estás rompiendo.",
    ),
];

#[derive(Debug, Default)]
pub struct GateReport {
    pub welcome_posted: bool,
    pub welcome_message: Option<(i64, i64)>,
    pub channels_configured: u32,
    pub channels_failed: u32,
    pub members_listed: bool,
    pub members_unlocked: u32,
    pub bots_removed: Vec<String>,
    pub bots_failed: Vec<String>,
    pub admin_roles: Vec<String>,
    pub lab_ready: bool,
    pub notes: Vec<String>,
}

struct RoleSet {
    miembro: serenity::RoleId,
    reglas: serenity::RoleId,
    assignable: bool,
    bot_role: Option<serenity::RoleId>,
}

struct RoleDraft {
    name: &'static str,
    colour: (u8, u8, u8),
    hoist: bool,
    mentionable: bool,
}

pub async fn apply_with_db(
    http: &serenity::Http,
    db: &Mutex<Connection>,
    guild_id: serenity::GuildId,
    bot_id: serenity::UserId,
) -> Result<GateReport, Error> {
    let guild_key = util::snowflake(guild_id.get());
    let existing = {
        let conn = util::lock(db);
        db::gate_message(&conn, guild_key)?
    };
    let report = apply(http, guild_id, bot_id, existing).await?;
    if let Some((channel_id, message_id)) = report.welcome_message {
        let conn = util::lock(db);
        db::set_gate_message(&conn, guild_key, channel_id, message_id)?;
    }
    Ok(report)
}

pub async fn apply(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    bot_id: serenity::UserId,
    existing_message: Option<(i64, i64)>,
) -> Result<GateReport, Error> {
    let mut report = GateReport::default();
    let guild = http.get_guild(guild_id).await?;
    let mut roles = guild_id.roles(http).await?;
    report.admin_roles = roles
        .values()
        .filter(|role| {
            !role.managed
                && role
                    .permissions
                    .contains(serenity::Permissions::ADMINISTRATOR)
        })
        .map(|role| role.name.clone())
        .collect();

    let Some(role_set) = ensure_roles(http, guild_id, bot_id, &mut roles, &mut report).await?
    else {
        return Ok(report);
    };

    let mut channels = guild_id.channels(http).await?;
    let welcome_id = ensure_welcome(http, guild_id, &mut channels, &mut report).await?;
    ensure_lab(http, guild_id, &mut channels, &mut report).await?;

    if let Some(welcome_id) = welcome_id {
        match publish_welcome(http, welcome_id, bot_id, &guild.name, existing_message).await {
            Ok(saved) => {
                report.welcome_posted = true;
                report.welcome_message = saved;
            }
            Err(err) if is_forbidden(&err) => {
                report.notes.push(
                    "No pude publicar en #bienvenida. Revisa que ServerJuan pueda enviar mensajes."
                        .into(),
                );
            }
            Err(err) => return Err(err.into()),
        }
    }

    if role_set.assignable {
        grandfather(http, guild_id, &role_set, &mut report).await?;
    } else {
        report.notes.push(
            "Los roles de bienvenida están por encima de ServerJuan. Arrástralo más arriba y usa /bienvenida."
                .into(),
        );
    }

    if role_set.bot_role.is_none() {
        report.notes.push(
            "No encontré el rol del bot, así que dejé los canales visibles para no dejarlo ciego."
                .into(),
        );
    } else {
        lock_channels(http, &channels, &role_set, &mut report).await?;
    }

    remove_redundant_bots(http, guild_id, bot_id, &roles, &mut report).await;
    Ok(report)
}

pub fn report_message(report: &GateReport) -> String {
    let mut lines = Vec::new();
    if report.channels_failed == 0 && report.channels_configured > 0 {
        lines.push(
            "Los canales están cerrados hasta elegir un rol y aceptar las reglas. #bienvenida sigue visible."
                .into(),
        );
    } else if report.channels_failed > 0 {
        lines.push(
            "No pude cerrar los canales. En ServerJuan marca Administrador, arrástralo por encima de los otros bots y usa /bienvenida."
                .into(),
        );
    }
    if report.welcome_posted {
        lines.push("El mensaje con el menú de roles está en #bienvenida.".into());
    }
    if report.lab_ready {
        lines.push(
            "Zona de código lista: #programacion, #ayuda-codigo, #proyectos y #experimentos."
                .into(),
        );
    }
    if report.members_listed {
        lines.push(format!(
            "Gente que ya estaba y sigue viendo el servidor: {}.",
            report.members_unlocked
        ));
    } else if report.channels_configured > 0 && report.channels_failed == 0 {
        lines.push(
            "Quien ya estaba entra por #bienvenida: elige un rol y pulsa Acepto las reglas.".into(),
        );
    }
    if !report.bots_removed.is_empty() {
        lines.push(format!(
            "Bots quitados: {}.",
            report.bots_removed.join(", ")
        ));
    }
    if !report.bots_failed.is_empty() {
        lines.push(format!(
            "No pude expulsar: {}. Con Administrador en ServerJuan, por encima de esos bots, /bienvenida los quita.",
            report.bots_failed.join(", ")
        ));
    }
    if !report.admin_roles.is_empty() {
        lines.push(format!(
            "Estos roles tienen Administrador y siguen viendo todo: {}.",
            report.admin_roles.join(", ")
        ));
    }
    lines.extend(report.notes.iter().cloned());
    lines.join("\n")
}

pub async fn on_component(
    http: &serenity::Http,
    component: &serenity::ComponentInteraction,
) -> Result<(), Error> {
    let custom_id = component.data.custom_id.as_str();
    if custom_id != SELECT_ID && custom_id != ACCEPT_ID {
        return Ok(());
    }
    let Some(guild_id) = component.guild_id else {
        return Ok(());
    };
    component.defer_ephemeral(http).await?;
    let text = match update_member(http, guild_id, component).await {
        Ok(text) => text,
        Err(err) => {
            tracing::error!(%err, "roles de bienvenida");
            "No pude actualizar tus roles. Inténtalo otra vez en un momento.".into()
        }
    };
    component
        .create_followup(
            http,
            serenity::CreateInteractionResponseFollowup::new()
                .ephemeral(true)
                .content(text),
        )
        .await?;
    Ok(())
}

async fn update_member(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    component: &serenity::ComponentInteraction,
) -> Result<String, Error> {
    let roles = guild_id.roles(http).await?;
    let Some(miembro) = find_role(&roles, "Miembro") else {
        return Ok("La bienvenida todavía no está lista.".into());
    };
    let Some(reglas) = find_role(&roles, "Reglas") else {
        return Ok("La bienvenida todavía no está lista.".into());
    };
    let user_id = component.user.id;
    let mut has = if let Some(member) = &component.member {
        member.roles.clone()
    } else {
        http.get_member(guild_id, user_id).await?.roles
    };

    let selected = match &component.data.kind {
        serenity::ComponentInteractionDataKind::StringSelect { values } => Some(values),
        _ => None,
    };
    if let Some(values) = selected {
        for interest in INTERESTS {
            let Some(role) = find_role(&roles, interest.role) else {
                continue;
            };
            let want = values.iter().any(|value| value == interest.key);
            if let Some(text) = assign(http, guild_id, user_id, role.id, want, &mut has).await? {
                return Ok(text);
            }
        }
    }

    let has_interest = INTERESTS.iter().any(|interest| {
        find_role(&roles, interest.role).is_some_and(|role| has.contains(&role.id))
    });
    let accept = component.data.custom_id == ACCEPT_ID;
    if accept && !has_interest {
        return Ok("Elige al menos un rol en el menú de arriba.".into());
    }
    if !has_interest {
        if let Some(text) = assign(http, guild_id, user_id, miembro.id, false, &mut has).await? {
            return Ok(text);
        }
        return Ok("Elige al menos un rol para ver los canales.".into());
    }
    if accept || has.contains(&reglas.id) {
        if let Some(text) = assign(http, guild_id, user_id, reglas.id, true, &mut has).await? {
            return Ok(text);
        }
        if let Some(text) = assign(http, guild_id, user_id, miembro.id, true, &mut has).await? {
            return Ok(text);
        }
        let names = interest_names(&roles, &has);
        return Ok(format!("Listo. Ya puedes ver los canales. Roles: {names}."));
    }
    let names = interest_names(&roles, &has);
    Ok(format!(
        "Roles guardados: {names}. Pulsa **Acepto las reglas** para ver los canales."
    ))
}

async fn assign(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    user_id: serenity::UserId,
    role_id: serenity::RoleId,
    want: bool,
    has: &mut Vec<serenity::RoleId>,
) -> Result<Option<String>, Error> {
    let present = has.contains(&role_id);
    if want == present {
        return Ok(None);
    }
    let result = if want {
        http.add_member_role(guild_id, user_id, role_id, Some("Bienvenida"))
            .await
    } else {
        http.remove_member_role(guild_id, user_id, role_id, Some("Bienvenida"))
            .await
    };
    if let Err(err) = result {
        if is_forbidden(&err) {
            return Ok(Some(
                "No pude cambiar el rol. Arrastra **ServerJuan** por encima de Miembro y vuelve a pulsar."
                    .into(),
            ));
        }
        return Err(err.into());
    }
    if want {
        has.push(role_id);
    } else {
        has.retain(|id| *id != role_id);
    }
    Ok(None)
}

fn interest_names(
    roles: &HashMap<serenity::RoleId, serenity::Role>,
    has: &[serenity::RoleId],
) -> String {
    let names: Vec<&str> = INTERESTS
        .iter()
        .filter(|interest| {
            find_role(roles, interest.role).is_some_and(|role| has.contains(&role.id))
        })
        .map(|interest| interest.role)
        .collect();
    if names.is_empty() {
        "ninguno".into()
    } else {
        names.join(", ")
    }
}

async fn ensure_roles(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    bot_id: serenity::UserId,
    roles: &mut HashMap<serenity::RoleId, serenity::Role>,
    report: &mut GateReport,
) -> Result<Option<RoleSet>, Error> {
    let bot_role = roles
        .values()
        .find(|role| role.tags.bot_id == Some(bot_id))
        .map(|role| role.id);
    let bot_position = bot_role
        .and_then(|id| roles.get(&id))
        .map(|role| role.position)
        .unwrap_or(0);

    let mut assignable = true;
    let miembro = match ensure_role(
        http,
        guild_id,
        roles,
        RoleDraft {
            name: "Miembro",
            colour: (87, 242, 135),
            hoist: true,
            mentionable: false,
        },
        bot_position,
        &mut assignable,
    )
    .await
    {
        Ok(id) => id,
        Err(err) if is_forbidden(&err) => {
            report
                .notes
                .push("No pude crear el rol Miembro. ServerJuan necesita Gestionar roles.".into());
            return Ok(None);
        }
        Err(err) => return Err(err.into()),
    };
    let reglas = match ensure_role(
        http,
        guild_id,
        roles,
        RoleDraft {
            name: "Reglas",
            colour: (153, 170, 181),
            hoist: false,
            mentionable: false,
        },
        bot_position,
        &mut assignable,
    )
    .await
    {
        Ok(id) => id,
        Err(err) if is_forbidden(&err) => {
            report.notes.push("No pude crear el rol Reglas.".into());
            return Ok(None);
        }
        Err(err) => return Err(err.into()),
    };

    for interest in INTERESTS {
        if let Err(err) = ensure_role(
            http,
            guild_id,
            roles,
            RoleDraft {
                name: interest.role,
                colour: interest.colour,
                hoist: false,
                mentionable: true,
            },
            bot_position,
            &mut assignable,
        )
        .await
        {
            if is_forbidden(&err) {
                report
                    .notes
                    .push(format!("No pude crear el rol {}.", interest.role));
                return Ok(None);
            }
            return Err(err.into());
        }
    }

    Ok(Some(RoleSet {
        miembro,
        reglas,
        assignable,
        bot_role,
    }))
}

async fn ensure_role(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    roles: &mut HashMap<serenity::RoleId, serenity::Role>,
    draft: RoleDraft,
    bot_position: u16,
    assignable: &mut bool,
) -> Result<serenity::RoleId, serenity::Error> {
    if let Some(role) = roles.values().find(|role| role.name == draft.name) {
        if role.position >= bot_position {
            *assignable = false;
        }
        return Ok(role.id);
    }
    let created = http
        .create_role(
            guild_id,
            &serenity::EditRole::new()
                .name(draft.name)
                .colour(serenity::Colour::from_rgb(
                    draft.colour.0,
                    draft.colour.1,
                    draft.colour.2,
                ))
                .hoist(draft.hoist)
                .mentionable(draft.mentionable)
                .permissions(serenity::Permissions::empty()),
            Some("Rol de bienvenida"),
        )
        .await?;
    let id = created.id;
    roles.insert(id, created);
    Ok(id)
}

async fn ensure_welcome(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    report: &mut GateReport,
) -> Result<Option<serenity::ChannelId>, Error> {
    let category = match ensure_category(http, guild_id, channels, "Bienvenida").await {
        Ok(id) => id,
        Err(err) if is_forbidden(&err) => {
            report
                .notes
                .push("No pude crear la categoría Bienvenida.".into());
            return Ok(find_text(channels, "bienvenida").map(|channel| channel.id));
        }
        Err(err) => return Err(err.into()),
    };
    match ensure_text(
        http,
        guild_id,
        channels,
        category,
        "bienvenida",
        "Elige un rol y acepta las reglas para ver el servidor.",
    )
    .await
    {
        Ok(id) => Ok(Some(id)),
        Err(err) if is_forbidden(&err) => {
            report.notes.push("No pude crear #bienvenida.".into());
            Ok(find_text(channels, "bienvenida").map(|channel| channel.id))
        }
        Err(err) => Err(err.into()),
    }
}

async fn ensure_lab(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    report: &mut GateReport,
) -> Result<(), Error> {
    let category = match ensure_category(http, guild_id, channels, "Programación").await {
        Ok(id) => id,
        Err(err) if is_forbidden(&err) => {
            report
                .notes
                .push("No pude crear la categoría Programación.".into());
            return Ok(());
        }
        Err(err) => return Err(err.into()),
    };
    for (name, topic) in LAB {
        if let Err(err) = ensure_text(http, guild_id, channels, category, name, topic).await {
            if is_forbidden(&err) {
                report.notes.push(format!("No pude crear #{name}."));
                return Ok(());
            }
            return Err(err.into());
        }
    }
    report.lab_ready = true;
    Ok(())
}

async fn ensure_category(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    channels: &mut HashMap<serenity::ChannelId, serenity::GuildChannel>,
    name: &str,
) -> Result<serenity::ChannelId, serenity::Error> {
    let wanted = compact_name(name);
    if let Some(channel) = channels.values().find(|channel| {
        channel.kind == serenity::ChannelType::Category && compact_name(&channel.name) == wanted
    }) {
        return Ok(channel.id);
    }
    let created = http
        .create_channel(
            guild_id,
            &serenity::CreateChannel::new(name).kind(serenity::ChannelType::Category),
            Some("Categoría del servidor"),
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
    topic: &str,
) -> Result<serenity::ChannelId, serenity::Error> {
    if let Some(channel) = find_text(channels, name) {
        return Ok(channel.id);
    }
    let created = http
        .create_channel(
            guild_id,
            &serenity::CreateChannel::new(name)
                .kind(serenity::ChannelType::Text)
                .category(parent)
                .topic(topic),
            Some("Canal del servidor"),
        )
        .await?;
    let id = created.id;
    channels.insert(id, created);
    Ok(id)
}

fn find_text<'a>(
    channels: &'a HashMap<serenity::ChannelId, serenity::GuildChannel>,
    name: &str,
) -> Option<&'a serenity::GuildChannel> {
    let wanted = compact_name(name);
    channels.values().find(|channel| {
        channel.kind == serenity::ChannelType::Text && compact_name(&channel.name) == wanted
    })
}

fn find_role<'a>(
    roles: &'a HashMap<serenity::RoleId, serenity::Role>,
    name: &str,
) -> Option<&'a serenity::Role> {
    roles.values().find(|role| role.name == name)
}

async fn publish_welcome(
    http: &serenity::Http,
    channel_id: serenity::ChannelId,
    bot_id: serenity::UserId,
    guild_name: &str,
    existing: Option<(i64, i64)>,
) -> Result<Option<(i64, i64)>, serenity::Error> {
    let embed = welcome_embed(guild_name);
    let components = welcome_components();
    if let Some((saved_channel, saved_message)) = existing.filter(|(channel, _)| *channel > 0) {
        let saved_channel = serenity::ChannelId::new(saved_channel as u64);
        let saved_message = serenity::MessageId::new(saved_message as u64);
        if saved_channel
            .edit_message(
                http,
                saved_message,
                serenity::EditMessage::new()
                    .embed(embed.clone())
                    .components(components.clone()),
            )
            .await
            .is_ok()
        {
            return Ok(Some((
                saved_channel.get() as i64,
                saved_message.get() as i64,
            )));
        }
    }

    if let Ok(messages) = channel_id
        .messages(http, serenity::GetMessages::new().limit(20))
        .await
    {
        if let Some(message) = messages.into_iter().find(|message| {
            message.author.id == bot_id
                && message
                    .embeds
                    .iter()
                    .any(|embed| embed.title.as_deref() == Some(WELCOME_TITLE))
        }) {
            message
                .channel_id
                .edit_message(
                    http,
                    message.id,
                    serenity::EditMessage::new()
                        .embed(embed.clone())
                        .components(components.clone()),
                )
                .await?;
            return Ok(Some((
                message.channel_id.get() as i64,
                message.id.get() as i64,
            )));
        }
    }

    let message = channel_id
        .send_message(
            http,
            serenity::CreateMessage::new()
                .embed(embed)
                .components(components),
        )
        .await?;
    Ok(Some((channel_id.get() as i64, message.id.get() as i64)))
}

fn welcome_embed(guild_name: &str) -> serenity::CreateEmbed {
    serenity::CreateEmbed::new()
        .title(WELCOME_TITLE)
        .colour(serenity::Colour::from_rgb(88, 101, 242))
        .description(format!(
            "Esto es **{guild_name}**: juegos, código y experimentos.\n\n\
             **Reglas**\n\
             • Respeta a la gente. Nada de insultos personales, spam ni NSFW.\n\
             • Lo que estés probando va en **#experimentos**.\n\
             • Elige al menos un rol. Puedes cambiarlo cuando quieras.\n\n\
             Pulsa **Acepto las reglas** para ver el resto del servidor."
        ))
}

fn welcome_components() -> Vec<serenity::CreateActionRow> {
    let options = INTERESTS
        .iter()
        .map(|interest| {
            serenity::CreateSelectMenuOption::new(interest.role, interest.key)
                .description(interest.description)
                .emoji(serenity::ReactionType::Unicode(interest.emoji.to_string()))
        })
        .collect();
    let menu = serenity::CreateSelectMenu::new(
        SELECT_ID,
        serenity::CreateSelectMenuKind::String { options },
    )
    .placeholder("Elige tus roles")
    .min_values(0)
    .max_values(INTERESTS.len() as u8);
    let button = serenity::CreateButton::new(ACCEPT_ID)
        .label("Acepto las reglas")
        .style(serenity::ButtonStyle::Success);
    vec![
        serenity::CreateActionRow::SelectMenu(menu),
        serenity::CreateActionRow::Buttons(vec![button]),
    ]
}

async fn grandfather(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    roles: &RoleSet,
    report: &mut GateReport,
) -> Result<(), Error> {
    let mut after = None;
    loop {
        let batch = match http.get_guild_members(guild_id, Some(1000), after).await {
            Ok(batch) => batch,
            Err(err) if is_forbidden(&err) => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        if batch.is_empty() {
            break;
        }
        report.members_listed = true;
        let count = batch.len();
        after = batch.last().map(|member| member.user.id.get());
        for member in batch {
            if member.user.bot {
                continue;
            }
            let mut unlocked = member.roles.contains(&roles.miembro);
            for role_id in [roles.reglas, roles.miembro] {
                if member.roles.contains(&role_id) {
                    continue;
                }
                if let Err(err) = http
                    .add_member_role(
                        guild_id,
                        member.user.id,
                        role_id,
                        Some("Miembro que ya estaba en el servidor"),
                    )
                    .await
                {
                    if is_forbidden(&err) {
                        report.notes.push(
                            "No pude dar Miembro a quien ya estaba. Esas personas entran por #bienvenida."
                                .into(),
                        );
                        return Ok(());
                    }
                    return Err(err.into());
                }
                unlocked = true;
            }
            if unlocked {
                report.members_unlocked += 1;
            }
        }
        if count < 1000 {
            break;
        }
    }
    Ok(())
}

async fn lock_channels(
    http: &serenity::Http,
    channels: &HashMap<serenity::ChannelId, serenity::GuildChannel>,
    roles: &RoleSet,
    report: &mut GateReport,
) -> Result<(), Error> {
    let welcome_categories: HashSet<serenity::ChannelId> = channels
        .values()
        .filter(|channel| {
            channel.kind == serenity::ChannelType::Category && is_welcome_category(&channel.name)
        })
        .map(|channel| channel.id)
        .collect();
    let mut ordered: Vec<&serenity::GuildChannel> = channels.values().collect();
    ordered.sort_by_key(|channel| !channel_is_open(channel, &welcome_categories));

    let Some(bot_role) = roles.bot_role else {
        return Ok(());
    };
    let everyone = channels
        .values()
        .next()
        .map(|channel| channel.guild_id.everyone_role());
    let Some(everyone) = everyone else {
        return Ok(());
    };

    for (index, channel) in ordered.iter().enumerate() {
        match apply_channel(
            http,
            channel,
            &welcome_categories,
            everyone,
            bot_role,
            roles.miembro,
        )
        .await
        {
            Ok(()) => report.channels_configured += 1,
            Err(err) if is_forbidden(&err) => {
                report.channels_failed = (ordered.len() - index) as u32;
                tracing::warn!(channel = %channel.name, %err, "sin permiso para cerrar canales");
                break;
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

async fn apply_channel(
    http: &serenity::Http,
    channel: &serenity::GuildChannel,
    welcome_categories: &HashSet<serenity::ChannelId>,
    everyone: serenity::RoleId,
    bot_role: serenity::RoleId,
    miembro: serenity::RoleId,
) -> Result<(), serenity::Error> {
    let open = channel_is_open(channel, welcome_categories);
    write_overwrite(
        http,
        channel,
        serenity::PermissionOverwriteType::Role(bot_role),
        BOT_ALLOW,
        serenity::Permissions::empty(),
    )
    .await?;
    if open {
        write_overwrite(
            http,
            channel,
            serenity::PermissionOverwriteType::Role(everyone),
            WELCOME_ALLOW,
            WELCOME_DENY,
        )
        .await?;
        write_overwrite(
            http,
            channel,
            serenity::PermissionOverwriteType::Role(miembro),
            WELCOME_ALLOW,
            WELCOME_DENY,
        )
        .await?;
    } else {
        write_overwrite(
            http,
            channel,
            serenity::PermissionOverwriteType::Role(miembro),
            MEMBER_ALLOW,
            serenity::Permissions::empty(),
        )
        .await?;
        write_overwrite(
            http,
            channel,
            serenity::PermissionOverwriteType::Role(everyone),
            serenity::Permissions::empty(),
            serenity::Permissions::VIEW_CHANNEL,
        )
        .await?;
    }
    Ok(())
}

async fn write_overwrite(
    http: &serenity::Http,
    channel: &serenity::GuildChannel,
    kind: serenity::PermissionOverwriteType,
    grant: serenity::Permissions,
    revoke: serenity::Permissions,
) -> Result<(), serenity::Error> {
    let Some(overwrite) = planned(&channel.permission_overwrites, kind, grant, revoke) else {
        return Ok(());
    };
    channel.id.create_permission(http, overwrite).await
}

fn planned(
    existing: &[serenity::PermissionOverwrite],
    kind: serenity::PermissionOverwriteType,
    grant: serenity::Permissions,
    revoke: serenity::Permissions,
) -> Option<serenity::PermissionOverwrite> {
    let current = existing.iter().find(|overwrite| overwrite.kind == kind);
    let (allow, deny) = apply_bits(
        current.map(|overwrite| overwrite.allow).unwrap_or_default(),
        current.map(|overwrite| overwrite.deny).unwrap_or_default(),
        grant,
        revoke,
    );
    if current.is_some_and(|overwrite| overwrite.allow == allow && overwrite.deny == deny) {
        return None;
    }
    Some(serenity::PermissionOverwrite { allow, deny, kind })
}

fn apply_bits(
    mut allow: serenity::Permissions,
    mut deny: serenity::Permissions,
    grant: serenity::Permissions,
    revoke: serenity::Permissions,
) -> (serenity::Permissions, serenity::Permissions) {
    allow.remove(revoke);
    deny.remove(grant);
    allow |= grant;
    deny |= revoke;
    (allow, deny)
}

async fn remove_redundant_bots(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    bot_id: serenity::UserId,
    roles: &HashMap<serenity::RoleId, serenity::Role>,
    report: &mut GateReport,
) {
    for role in roles.values() {
        let Some(bot_user) = role.tags.bot_id else {
            continue;
        };
        if bot_user == bot_id || !is_redundant_bot(&role.name) {
            continue;
        }
        match http
            .kick_member(
                guild_id,
                bot_user,
                Some("Bot duplicado: la bienvenida y el XP los hace este bot"),
            )
            .await
        {
            Ok(()) => report.bots_removed.push(role.name.clone()),
            Err(err) => {
                tracing::warn!(bot = %role.name, %err, "no se pudo expulsar el bot");
                report.bots_failed.push(role.name.clone());
            }
        }
    }
}

fn channel_is_open(
    channel: &serenity::GuildChannel,
    welcome_categories: &HashSet<serenity::ChannelId>,
) -> bool {
    if channel.kind == serenity::ChannelType::Category {
        return is_welcome_category(&channel.name);
    }
    is_welcome_channel(&channel.name)
        || channel
            .parent_id
            .is_some_and(|parent| welcome_categories.contains(&parent))
}

fn is_welcome_category(name: &str) -> bool {
    compact_name(name) == "bienvenida"
}

fn is_welcome_channel(name: &str) -> bool {
    matches!(
        compact_name(name).as_str(),
        "bienvenida" | "reglas" | "roles"
    )
}

fn compact_name(name: &str) -> String {
    theme::strip_season(name)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
}

fn is_redundant_bot(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect();
    name.contains("mee6") || name.contains("carlbot") || name.contains("flavibot")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_clears_the_same_deny_bit() {
        let (allow, deny) = apply_bits(
            serenity::Permissions::empty(),
            serenity::Permissions::VIEW_CHANNEL,
            serenity::Permissions::VIEW_CHANNEL,
            serenity::Permissions::empty(),
        );
        assert!(allow.contains(serenity::Permissions::VIEW_CHANNEL));
        assert!(!deny.contains(serenity::Permissions::VIEW_CHANNEL));
    }

    #[test]
    fn welcome_names_stay_open() {
        assert!(is_welcome_category("Bienvenida 🎄"));
        assert!(is_welcome_channel("reglas"));
        assert!(!is_welcome_channel("general"));
        assert!(!is_welcome_category("Programación"));
    }

    #[test]
    fn only_duplicate_bots_are_removed() {
        assert!(is_redundant_bot("MEE6"));
        assert!(is_redundant_bot("Carl-bot"));
        assert!(is_redundant_bot("FlaviBot"));
        assert!(!is_redundant_bot("Hydra"));
        assert!(!is_redundant_bot("Cobbleverse"));
        assert!(!is_redundant_bot("SharpEdge Dev"));
        assert!(!is_redundant_bot("ServerJuan"));
    }
}
