use poise::serenity_prelude as serenity;

use crate::Error;

const MOVE: serenity::Permissions = serenity::Permissions::MOVE_MEMBERS;

#[derive(Debug, Default)]
pub struct LockReport {
    pub channels: u32,
    pub roles: u32,
    pub admin_roles: Vec<String>,
    pub skipped_roles: Vec<String>,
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
    for role in roles.values() {
        if role
            .permissions
            .contains(serenity::Permissions::ADMINISTRATOR)
            && !role.managed
        {
            report.admin_roles.push(role.name.clone());
        }
        if role.managed || !role.permissions.contains(MOVE) {
            continue;
        }
        let updated = role.permissions.difference(MOVE);
        let edit = serenity::EditRole::new()
            .permissions(updated)
            .audit_log_reason("Solo el dueño puede mover miembros");
        match guild_id.edit_role(http, role.id, edit).await {
            Ok(_) => report.roles += 1,
            Err(err) => {
                tracing::warn!(role = %role.name, %err, "no se pudo quitar Mover miembros");
                report.skipped_roles.push(role.name.clone());
            }
        }
    }

    let channels = guild_id.channels(http).await?;
    let everyone = guild_id.everyone_role();
    for (channel_id, channel) in channels {
        if !matches!(
            channel.kind,
            serenity::ChannelType::Voice | serenity::ChannelType::Stage
        ) {
            continue;
        }
        let changed_everyone = sync_overwrite(
            http,
            channel_id,
            &channel.permission_overwrites,
            serenity::PermissionOverwriteType::Role(everyone),
            false,
        )
        .await?;
        let changed_owner = sync_overwrite(
            http,
            channel_id,
            &channel.permission_overwrites,
            serenity::PermissionOverwriteType::Member(owner_id),
            true,
        )
        .await?;
        if changed_everyone || changed_owner {
            report.channels += 1;
        }
    }
    Ok(report)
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
            "\nNo pude editar estos roles (están por encima del bot): {}.",
            report.skipped_roles.join(", ")
        ));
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
