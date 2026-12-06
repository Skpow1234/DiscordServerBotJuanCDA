use chrono::Datelike;
use poise::serenity_prelude as serenity;

use crate::util::is_forbidden;

const CATEGORIES: &[&str] = &[
    "Bienvenida",
    "Zona Gamer",
    "Música",
    "LoL",
    "Programación",
    "Off-topic",
];

const SEASON_EMOJIS: &[&str] = &[
    "❄️", "❤️", "🌸", "🌼", "🌿", "🌞", "🏖️", "🎆", "🍂", "🎃", "🦃", "🎄",
];

pub fn emoji_for_month(month: u32) -> &'static str {
    match month {
        1 => "❄️",
        2 => "❤️",
        3 => "🌸",
        4 => "🌼",
        5 => "🌿",
        6 => "🌞",
        7 => "🏖️",
        8 => "🎆",
        9 => "🍂",
        10 => "🎃",
        11 => "🦃",
        12 => "🎄",
        _ => "✨",
    }
}

pub fn strip_season(name: &str) -> String {
    let mut base = name.to_string();
    for emoji in SEASON_EMOJIS {
        base = base.replace(&format!(" {emoji}"), "");
        base = base.replace(emoji, "");
    }
    base.trim().to_string()
}

fn compact(name: &str) -> String {
    strip_season(name)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Returns the renamed category when `current` is one of the themed categories.
pub fn themed_name(current: &str, emoji: &str) -> Option<String> {
    let base = strip_season(current);
    let folded = compact(&base);
    let known = CATEGORIES
        .iter()
        .any(|category| compact(category) == folded);
    if !known {
        return None;
    }
    Some(format!("{base} {emoji}"))
}

pub async fn apply(ctx: &serenity::Context) {
    let emoji = emoji_for_month(chrono::Utc::now().month());
    let guild_ids = guild_ids(ctx).await;
    for guild_id in guild_ids {
        let channels = match guild_id.channels(&ctx.http).await {
            Ok(channels) => channels,
            Err(err) => {
                tracing::warn!(%guild_id, %err, "no se pudieron leer los canales");
                continue;
            }
        };

        for (channel_id, channel) in channels {
            if channel.kind != serenity::ChannelType::Category {
                continue;
            }
            let Some(new_name) = themed_name(&channel.name, emoji) else {
                continue;
            };
            if new_name == channel.name {
                continue;
            }
            let edit = serenity::EditChannel::new()
                .name(&new_name)
                .audit_log_reason("Tema de temporada");
            if let Err(err) = channel_id.edit(&ctx.http, edit).await {
                if !is_forbidden(&err) {
                    tracing::warn!(%channel_id, %err, "no se pudo renombrar la categoría");
                }
            }
        }
    }
}

async fn guild_ids(ctx: &serenity::Context) -> Vec<serenity::GuildId> {
    let cached = ctx.cache.guilds();
    if !cached.is_empty() {
        return cached;
    }
    match ctx.http.get_guilds(None, Some(200)).await {
        Ok(guilds) => guilds.into_iter().map(|guild| guild.id).collect(),
        Err(err) => {
            tracing::warn!(%err, "no se pudieron listar los servidores");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_plain_and_already_decorated_names() {
        assert_eq!(
            themed_name("Bienvenida", "🎄").as_deref(),
            Some("Bienvenida 🎄")
        );
        assert_eq!(
            themed_name("Bienvenida 🎄", "❄️").as_deref(),
            Some("Bienvenida ❄️")
        );
        assert_eq!(
            themed_name("Zona Gamer", "🌞").as_deref(),
            Some("Zona Gamer 🌞")
        );
    }

    #[test]
    fn leaves_other_categories_alone() {
        assert_eq!(themed_name("Privados", "🎄"), None);
        assert_eq!(
            themed_name("Bienvenida 🎄", "🎄").as_deref(),
            Some("Bienvenida 🎄")
        );
    }
}
