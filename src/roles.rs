use poise::serenity_prelude as serenity;

use crate::util::is_forbidden;
use crate::Error;

const KEEP_ROLE: &str = "el profana primas";

const STAFF: serenity::Permissions = serenity::Permissions::ADMINISTRATOR
    .union(serenity::Permissions::KICK_MEMBERS)
    .union(serenity::Permissions::BAN_MEMBERS)
    .union(serenity::Permissions::MANAGE_CHANNELS)
    .union(serenity::Permissions::MANAGE_GUILD)
    .union(serenity::Permissions::MANAGE_ROLES)
    .union(serenity::Permissions::MANAGE_MESSAGES)
    .union(serenity::Permissions::MANAGE_WEBHOOKS)
    .union(serenity::Permissions::MANAGE_NICKNAMES)
    .union(serenity::Permissions::MANAGE_THREADS)
    .union(serenity::Permissions::MANAGE_EVENTS)
    .union(serenity::Permissions::MANAGE_GUILD_EXPRESSIONS)
    .union(serenity::Permissions::MODERATE_MEMBERS)
    .union(serenity::Permissions::MOVE_MEMBERS)
    .union(serenity::Permissions::MUTE_MEMBERS)
    .union(serenity::Permissions::DEAFEN_MEMBERS)
    .union(serenity::Permissions::PRIORITY_SPEAKER);

#[derive(Debug, Default)]
pub struct RoleReport {
    pub replaced: Vec<String>,
    pub kept: Vec<String>,
    pub failed: Vec<String>,
    pub notes: Vec<String>,
}

struct OldRole {
    id: serenity::RoleId,
    name: String,
    colour: serenity::Colour,
    hoist: bool,
    mentionable: bool,
    permissions: serenity::Permissions,
}

pub async fn replace_bloated(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
) -> Result<RoleReport, Error> {
    let mut report = RoleReport::default();
    let roles = guild_id.roles(http).await?;
    let everyone = guild_id.everyone_role();
    let mut old_roles = Vec::new();
    let mut clean_ids = Vec::new();

    for role in roles.values() {
        if role.id == everyone || role.managed || is_kept(&role.name) {
            if is_kept(&role.name) {
                report.kept.push(role.name.clone());
            }
            continue;
        }
        if is_bloated(role.permissions) {
            old_roles.push(OldRole {
                id: role.id,
                name: role.name.clone(),
                colour: role.colour,
                hoist: role.hoist,
                mentionable: role.mentionable,
                permissions: role.permissions,
            });
        } else {
            clean_ids.push((role.name.clone(), role.id));
        }
    }

    let members = match list_members(http, guild_id).await {
        Ok(members) => members,
        Err(err) if is_forbidden(&err) => {
            report.notes.push(
                "No pude ver la lista de miembros, así que no toqué los roles viejos.".into(),
            );
            return Ok(report);
        }
        Err(err) => return Err(err.into()),
    };

    for old in old_roles {
        let (new_id, created) = match fresh_role(http, guild_id, &old, &clean_ids).await {
            Ok(role) => role,
            Err(err) if is_forbidden(&err) => {
                report.failed.push(old.name);
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        if !copy_members(http, guild_id, old.id, new_id, &members).await? {
            rollback_created(http, guild_id, new_id, created).await;
            report.failed.push(old.name);
            continue;
        }
        match http
            .delete_role(
                guild_id,
                old.id,
                Some("El nombre pasa a un rol sin permisos de administración"),
            )
            .await
        {
            Ok(()) => {
                clean_ids.push((old.name.clone(), new_id));
                report.replaced.push(old.name);
            }
            Err(err) if is_forbidden(&err) => {
                rollback_created(http, guild_id, new_id, created).await;
                report.failed.push(old.name);
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(report)
}

pub fn report_message(report: &RoleReport) -> String {
    let mut lines = Vec::new();
    if report.replaced.is_empty() && report.failed.is_empty() {
        lines.push("No quedaban roles viejos con permisos de administración.".into());
    }
    if !report.replaced.is_empty() {
        lines.push(format!(
            "Roles rehechos con el mismo nombre y sin permisos de administración: {}.",
            report.replaced.join(", ")
        ));
    }
    if !report.kept.is_empty() {
        lines.push(format!("Se queda igual: {}.", report.kept.join(", ")));
    }
    if !report.failed.is_empty() {
        lines.push(format!(
            "No pude reemplazar: {}. Arrastra ServerJuan por encima de esos roles y usa /roles_viejos.",
            report.failed.join(", ")
        ));
    }
    lines.extend(report.notes.iter().cloned());
    lines.join("\n")
}

async fn fresh_role(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    old: &OldRole,
    clean_ids: &[(String, serenity::RoleId)],
) -> Result<(serenity::RoleId, bool), serenity::Error> {
    if let Some((_, id)) = clean_ids.iter().find(|(name, _)| name == &old.name) {
        return Ok((*id, false));
    }
    let created = http
        .create_role(
            guild_id,
            &serenity::EditRole::new()
                .name(&old.name)
                .colour(old.colour)
                .hoist(old.hoist)
                .mentionable(old.mentionable)
                .permissions(without_staff(old.permissions)),
            Some("Mismo nombre, sin permisos de administración"),
        )
        .await?;
    Ok((created.id, true))
}

async fn rollback_created(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    role_id: serenity::RoleId,
    created: bool,
) {
    if !created {
        return;
    }
    if let Err(err) = http
        .delete_role(guild_id, role_id, Some("No se pudo quitar el rol viejo"))
        .await
    {
        tracing::warn!(%err, "no se pudo deshacer el rol nuevo");
    }
}

async fn copy_members(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    old_id: serenity::RoleId,
    new_id: serenity::RoleId,
    members: &[serenity::Member],
) -> Result<bool, Error> {
    for member in members {
        if member.user.bot || !member.roles.contains(&old_id) || member.roles.contains(&new_id) {
            continue;
        }
        if let Err(err) = http
            .add_member_role(
                guild_id,
                member.user.id,
                new_id,
                Some("Pasa al rol nuevo con el mismo nombre"),
            )
            .await
        {
            if is_forbidden(&err) {
                return Ok(false);
            }
            return Err(err.into());
        }
    }
    Ok(true)
}

async fn list_members(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
) -> Result<Vec<serenity::Member>, serenity::Error> {
    let mut members = Vec::new();
    let mut after = None;
    loop {
        let batch = http.get_guild_members(guild_id, Some(1000), after).await?;
        if batch.is_empty() {
            break;
        }
        let count = batch.len();
        after = batch.last().map(|member| member.user.id.get());
        members.extend(batch);
        if count < 1000 {
            break;
        }
    }
    Ok(members)
}

fn is_kept(name: &str) -> bool {
    role_key(name) == KEEP_ROLE
}

fn is_bloated(permissions: serenity::Permissions) -> bool {
    permissions.intersects(STAFF)
}

fn without_staff(mut permissions: serenity::Permissions) -> serenity::Permissions {
    permissions.remove(STAFF);
    permissions
}

const LISTED: &[&str] = &[
    "miembro",
    "reglas",
    "lol",
    "valorant",
    "minecraft",
    "steam",
    "programación",
    "experimentos",
];

#[derive(Debug, Default)]
pub struct DropReport {
    pub removed: Vec<String>,
    pub failed_remove: Vec<String>,
    pub assigned: Vec<(String, u32)>,
    pub opened_channels: u32,
    pub notes: Vec<String>,
}

pub async fn drop_listed_roles(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    welcome: Option<(i64, i64)>,
) -> Result<DropReport, Error> {
    let mut report = DropReport::default();
    let roles = guild_id.roles(http).await?;
    let everyone = guild_id.everyone_role();
    let me = http.get_current_user().await?;
    let bot_position = roles
        .values()
        .find(|role| role.tags.bot_id == Some(me.id))
        .map(|role| role.position)
        .unwrap_or(0);
    let mut community: Vec<(String, serenity::RoleId)> = roles
        .values()
        .filter(|role| {
            role.id != everyone
                && !role.managed
                && !is_listed(&role.name)
                && !is_bloated(role.permissions)
                && role.position < bot_position
        })
        .map(|role| (role.name.clone(), role.id))
        .collect();
    community.sort_by(|left, right| left.0.cmp(&right.0));

    let members = match list_members(http, guild_id).await {
        Ok(members) => members,
        Err(err) if is_forbidden(&err) => {
            report
                .notes
                .push("No pude ver los miembros, así que no asigné roles.".into());
            Vec::new()
        }
        Err(err) => return Err(err.into()),
    };

    if community.is_empty() {
        report
            .notes
            .push("No hay otros roles sin administración por debajo de ServerJuan.".into());
    } else if !members.is_empty() {
        let mut counts = vec![0u32; community.len()];
        let humans: Vec<_> = members.iter().filter(|member| !member.user.bot).collect();
        for member in humans {
            if let Some(index) = community
                .iter()
                .position(|(_, role_id)| member.roles.contains(role_id))
            {
                counts[index] += 1;
                continue;
            }
            let index = (member.user.id.get() as usize) % community.len();
            let (name, role_id) = &community[index];
            match http
                .add_member_role(
                    guild_id,
                    member.user.id,
                    *role_id,
                    Some("Reparte un rol sin administración"),
                )
                .await
            {
                Ok(()) => counts[index] += 1,
                Err(err) if is_forbidden(&err) => {
                    let note = format!("No pude dar el rol {name}.");
                    if !report.notes.contains(&note) {
                        report.notes.push(note);
                    }
                }
                Err(err) => return Err(err.into()),
            }
        }
        report.assigned = community
            .iter()
            .zip(counts)
            .filter(|(_, count)| *count > 0)
            .map(|((name, _), count)| (name.clone(), count))
            .collect();
    }

    report.opened_channels = open_channels(http, guild_id).await?;
    clear_welcome(http, welcome).await;

    for role in roles.values() {
        if !is_listed(&role.name) {
            continue;
        }
        match http
            .delete_role(guild_id, role.id, Some("Quitar roles de la bienvenida"))
            .await
        {
            Ok(()) => report.removed.push(role.name.clone()),
            Err(err) if is_forbidden(&err) => report.failed_remove.push(role.name.clone()),
            Err(err) => return Err(err.into()),
        }
    }
    Ok(report)
}

pub fn drop_message(report: &DropReport) -> String {
    let mut lines = Vec::new();
    if !report.removed.is_empty() {
        lines.push(format!("Roles quitados: {}.", report.removed.join(", ")));
    }
    if !report.failed_remove.is_empty() {
        lines.push(format!(
            "No pude quitar: {}.",
            report.failed_remove.join(", ")
        ));
    }
    if !report.assigned.is_empty() {
        let parts: Vec<String> = report
            .assigned
            .iter()
            .map(|(name, count)| format!("{name} ({count})"))
            .collect();
        lines.push(format!("Roles repartidos: {}.", parts.join(", ")));
    }
    if report.opened_channels > 0 {
        lines.push(format!(
            "Canales visibles otra vez: {}.",
            report.opened_channels
        ));
    }
    lines.extend(report.notes.iter().cloned());
    lines.join("\n")
}

async fn open_channels(http: &serenity::Http, guild_id: serenity::GuildId) -> Result<u32, Error> {
    let channels = guild_id.channels(http).await?;
    let everyone = guild_id.everyone_role();
    let mut opened = 0;
    for channel in channels.values() {
        let Some(current) = channel
            .permission_overwrites
            .iter()
            .find(|overwrite| overwrite.kind == serenity::PermissionOverwriteType::Role(everyone))
        else {
            continue;
        };
        if !current.deny.contains(serenity::Permissions::VIEW_CHANNEL) {
            continue;
        }
        let mut deny = current.deny;
        deny.remove(serenity::Permissions::VIEW_CHANNEL);
        channel
            .id
            .create_permission(
                http,
                serenity::PermissionOverwrite {
                    allow: current.allow,
                    deny,
                    kind: serenity::PermissionOverwriteType::Role(everyone),
                },
            )
            .await?;
        opened += 1;
    }
    Ok(opened)
}

async fn clear_welcome(http: &serenity::Http, welcome: Option<(i64, i64)>) {
    let Some((channel_id, message_id)) =
        welcome.filter(|(channel, message)| *channel > 0 && *message > 0)
    else {
        return;
    };
    let channel_id = serenity::ChannelId::new(channel_id as u64);
    let message_id = serenity::MessageId::new(message_id as u64);
    if let Err(err) = channel_id
        .edit_message(
            http,
            message_id,
            serenity::EditMessage::new()
                .content("El servidor está abierto.")
                .embeds(Vec::new())
                .components(Vec::new()),
        )
        .await
    {
        tracing::warn!(%err, "no se pudo quitar el menú de bienvenida");
    }
}

fn is_listed(name: &str) -> bool {
    let key = role_key(name);
    LISTED.contains(&key.as_str())
}

fn role_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staff_bits_come_off_and_chat_bits_stay() {
        let permissions = serenity::Permissions::ADMINISTRATOR
            | serenity::Permissions::SEND_MESSAGES
            | serenity::Permissions::KICK_MEMBERS;
        let cleaned = without_staff(permissions);
        assert!(!is_bloated(cleaned));
        assert!(cleaned.contains(serenity::Permissions::SEND_MESSAGES));
        assert!(is_bloated(serenity::Permissions::MANAGE_ROLES));
        assert!(!is_bloated(serenity::Permissions::VIEW_CHANNEL));
    }

    #[test]
    fn profana_primas_is_kept() {
        assert!(is_kept("El profana primas"));
        assert!(is_kept("  el   profana primas "));
        assert!(!is_kept("Putas cuasi admins"));
    }

    #[test]
    fn image_roles_are_listed() {
        assert!(is_listed("Miembro"));
        assert!(is_listed("Reglas"));
        assert!(is_listed("LoL"));
        assert!(is_listed("Programación"));
        assert!(is_listed("Experimentos"));
        assert!(!is_listed("El profana primas"));
    }
}
