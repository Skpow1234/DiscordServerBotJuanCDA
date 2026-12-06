use poise::serenity_prelude as serenity;

use crate::util::is_forbidden;
use crate::Error;

const MOVE: serenity::Permissions = serenity::Permissions::MOVE_MEMBERS;

#[derive(Debug, Default)]
pub struct LockReport {
    pub channels: u32,
    pub roles: u32,
    pub bot_can_lock: bool,
    pub admin_roles: Vec<String>,
    pub skipped_roles: Vec<String>,
    pub skipped_channels: Vec<String>,
}

pub fn set_move_bit(
    mut allow: serenity::Permissions,
    mut deny: serenity::Permissions,
    grant: bool,
) -> (serenity::Permissions, serenity::Permissions) {
    if grant {
        allow.insert(MOVE);
        deny.remove(MOVE);
    } else {
        deny.insert(MOVE);
        allow.remove(MOVE);
    }
    (allow, deny)
}

pub async fn lock_guild(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    owner_id: serenity::UserId,
) -> Result<LockReport, Error> {
    let mut report = LockReport::default();
    let roles = guild_id.roles(http).await?;
    let admins: Vec<String> = roles
        .values()
        .filter(|role| role.permissions.contains(serenity::Permissions::ADMINISTRATOR))
        .map(|role| {
            if role.managed {
                format!("{} (bot)", role.name)
            } else {
                role.name.clone()
            }
        })
        .collect();
    tracing::info!(
        "roles con administrador: {}",
        if admins.is_empty() {
            "ninguno".to_string()
        } else {
            admins.join(", ")
        }
    );
    report.bot_can_lock = bot_can_move(http, guild_id, &roles).await?;
    for role in roles.values() {
        let had_admin = !role.managed
            && role
                .permissions
                .contains(serenity::Permissions::ADMINISTRATOR);
        if had_admin {
            report.admin_roles.push(role.name.clone());
        }
        let mut updated = role.permissions;
        updated.remove(MOVE);
        if role.managed || updated == role.permissions {
            continue;
        }
        let edit = serenity::EditRole::new().permissions(updated);
        match http
            .edit_role(
                guild_id,
                role.id,
                &edit,
                Some("Solo el dueño puede mover miembros"),
            )
            .await
        {
            Ok(_) => report.roles += 1,
            Err(err) => {
                tracing::warn!(role = %role.name, %err, "no se pudo editar el rol");
                report.skipped_roles.push(role.name.clone());
            }
        }
    }

    let channels = guild_id.channels(http).await?;
    let everyone = guild_id.everyone_role();
    let mut blocked = false;
    for (channel_id, channel) in channels {
        if !matches!(
            channel.kind,
            serenity::ChannelType::Voice | serenity::ChannelType::Stage
        ) {
            continue;
        }
        if blocked {
            report.skipped_channels.push(channel.name.clone());
            continue;
        }
        let changed_everyone = sync_overwrite(
            http,
            channel_id,
            &channel.permission_overwrites,
            serenity::PermissionOverwriteType::Role(everyone),
            false,
        )
        .await;
        let changed_owner = sync_overwrite(
            http,
            channel_id,
            &channel.permission_overwrites,
            serenity::PermissionOverwriteType::Member(owner_id),
            true,
        )
        .await;
        match (changed_everyone, changed_owner) {
            (Ok(everyone_changed), Ok(owner_changed)) => {
                if everyone_changed || owner_changed {
                    report.channels += 1;
                }
            }
            (Err(err), _) | (_, Err(err)) => {
                tracing::warn!(channel = %channel.name, %err, "no se pudo actualizar el canal");
                if is_box_forbidden(&err) {
                    blocked = true;
                }
                report.skipped_channels.push(channel.name.clone());
            }
        }
    }
    Ok(report)
}

async fn bot_can_move(
    http: &serenity::Http,
    guild_id: serenity::GuildId,
    roles: &std::collections::HashMap<serenity::RoleId, serenity::Role>,
) -> Result<bool, Error> {
    let me = http.get_current_user().await?;
    let mut computed = roles
        .get(&guild_id.everyone_role())
        .map(|role| role.permissions)
        .unwrap_or_default();
    if let Ok(member) = http.get_member(guild_id, me.id).await {
        for role_id in member.roles {
            if let Some(role) = roles.get(&role_id) {
                computed |= role.permissions;
            }
        }
    }
    Ok(computed.contains(serenity::Permissions::ADMINISTRATOR) || computed.contains(MOVE))
}

fn is_box_forbidden(err: &Error) -> bool {
    err.downcast_ref::<serenity::Error>()
        .is_some_and(is_forbidden)
}

async fn sync_overwrite(
    http: &serenity::Http,
    channel_id: serenity::ChannelId,
    existing: &[serenity::PermissionOverwrite],
    kind: serenity::PermissionOverwriteType,
    grant: bool,
) -> Result<bool, Error> {
    let current = existing.iter().find(|overwrite| overwrite.kind == kind);
    let (allow, deny) = match current {
        Some(overwrite) => set_move_bit(overwrite.allow, overwrite.deny, grant),
        None => set_move_bit(
            serenity::Permissions::empty(),
            serenity::Permissions::empty(),
            grant,
        ),
    };
    if current.is_some_and(|overwrite| overwrite.allow == allow && overwrite.deny == deny) {
        return Ok(false);
    }
    channel_id
        .create_permission(http, serenity::PermissionOverwrite { allow, deny, kind })
        .await?;
    Ok(true)
}

pub fn report_message(report: &LockReport) -> String {
    let mut message = format!(
        "Solo el dueño del servidor puede mover gente entre canales de voz. Los demás pueden entrar y salir por su cuenta.\nCanales actualizados: {}.\nRoles sin permiso de mover: {}.",
        report.channels, report.roles
    );
    if !report.admin_roles.is_empty() {
        message.push_str(&format!(
            "\nEstos roles tienen Administrador, así que todavía pueden mover gente: {}.",
            report.admin_roles.join(", ")
        ));
    }
    if !report.skipped_roles.is_empty() {
        message.push_str(&format!(
            "\nNo pude editar estos roles porque el rol del bot está por debajo: {}.",
            report.skipped_roles.join(", ")
        ));
    }
    if !report.skipped_channels.is_empty() {
        message.push_str(&format!(
            "\nNo pude cambiar estos canales: {}.",
            report.skipped_channels.join(", ")
        ));
        if !report.bot_can_lock {
            message.push_str(
                "\nEn el rol ServerJuan marca Mover miembros, o Administrador, y arrástralo por encima de los demás.",
            );
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_clears_deny_and_deny_clears_grant() {
        let (allow, deny) = set_move_bit(serenity::Permissions::empty(), MOVE, true);
        assert!(allow.contains(MOVE));
        assert!(!deny.contains(MOVE));

        let (allow, deny) = set_move_bit(
            MOVE | serenity::Permissions::SPEAK,
            serenity::Permissions::empty(),
            false,
        );
        assert!(!allow.contains(MOVE));
        assert!(allow.contains(serenity::Permissions::SPEAK));
        assert!(deny.contains(MOVE));
    }
}
