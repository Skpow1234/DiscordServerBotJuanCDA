mod champions;
mod commands;
mod db;
mod gate;
mod moves;
mod roles;
mod theme;
mod util;

use std::collections::HashMap;
use std::sync::Mutex;

use poise::serenity_prelude as serenity;
use rusqlite::Connection;

pub struct Data {
    db: Mutex<Connection>,
    owner_id: u64,
    enable_message_xp: bool,
    voice_join: Mutex<HashMap<(u64, u64), i64>>,
    last_msg: Mutex<HashMap<u64, i64>>,
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Context<'a> = poise::Context<'a, Data, Error>;

const THEME_INTERVAL: std::time::Duration = std::time::Duration::from_secs(12 * 60 * 60);

#[tokio::main]
async fn main() {
    init_tracing();
    dotenvy::dotenv().ok();

    let token = std::env::var("DISCORD_TOKEN").unwrap_or_default();
    if token.trim().is_empty() {
        eprintln!("Falta DISCORD_TOKEN en .env");
        std::process::exit(1);
    }

    let owner_id = match std::env::var("OWNER_ID") {
        Err(_) => 0,
        Ok(value) if value.trim().is_empty() => 0,
        Ok(value) => match value.trim().parse::<u64>() {
            Ok(id) => id,
            Err(_) => {
                eprintln!("OWNER_ID no es un número válido: {value}");
                std::process::exit(1);
            }
        },
    };
    let enable_message_xp = std::env::var("ENABLE_MESSAGE_XP").ok().as_deref() == Some("1");
    let db_path = std::env::var("DB_PATH").unwrap_or_else(|_| "guild_data.sqlite3".to_string());

    let mut intents =
        serenity::GatewayIntents::GUILDS | serenity::GatewayIntents::GUILD_VOICE_STATES;
    if enable_message_xp {
        intents |=
            serenity::GatewayIntents::GUILD_MESSAGES | serenity::GatewayIntents::MESSAGE_CONTENT;
    }

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            event_handler: |framework, event| Box::pin(on_event(framework, event)),
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            let db_path = db_path.clone();
            Box::pin(async move {
                let db = Mutex::new(db::open(std::path::Path::new(&db_path))?);
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                let guilds = ctx.http.get_guilds(None, Some(200)).await?;
                for partial in &guilds {
                    if let Err(err) = poise::builtins::register_in_guild(
                        ctx,
                        &framework.options().commands,
                        partial.id,
                    )
                    .await
                    {
                        tracing::warn!(guild_id = %partial.id, %err, "no se pudieron registrar los comandos del servidor");
                    }
                    match ctx.http.get_guild(partial.id).await {
                        Ok(guild) => {
                            match moves::lock_guild(&ctx.http, guild.id, guild.owner_id).await {
                                Ok(report) => tracing::info!("{}", moves::report_message(&report)),
                                Err(err) => tracing::error!(guild_id = %guild.id, %err, "no se pudo limitar quién mueve gente"),
                            }
                            let welcome = {
                                let conn = util::lock(&db);
                                db::gate_message(&conn, util::snowflake(guild.id.get()))?
                            };
                            match roles::drop_listed_roles(&ctx.http, guild.id, welcome).await {
                                Ok(report) => tracing::info!("{}", roles::drop_message(&report)),
                                Err(err) => tracing::error!(guild_id = %guild.id, %err, "no se pudieron quitar los roles de la imagen"),
                            }
                            match roles::replace_bloated(&ctx.http, guild.id).await {
                                Ok(report) => tracing::info!("{}", roles::report_message(&report)),
                                Err(err) => tracing::error!(guild_id = %guild.id, %err, "no se pudieron reemplazar los roles viejos"),
                            }
                        }
                        Err(err) => tracing::warn!(guild_id = %partial.id, %err, "no se pudo leer el servidor"),
                    }
                }
                let http_ctx = ctx.clone();
                tokio::spawn(async move {
                    let mut interval = tokio::time::interval(THEME_INTERVAL);
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        theme::apply(&http_ctx).await;
                    }
                });
                Ok(Data {
                    db,
                    owner_id,
                    enable_message_xp,
                    voice_join: Mutex::new(HashMap::new()),
                    last_msg: Mutex::new(HashMap::new()),
                })
            })
        })
        .build();

    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await
        .expect("No se pudo crear el cliente de Discord");

    if let Err(err) = client.start().await {
        tracing::error!(%err, "el cliente de Discord se detuvo");
        std::process::exit(1);
    }
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

async fn on_event(
    framework: poise::FrameworkContext<'_, Data, Error>,
    event: &serenity::FullEvent,
) -> Result<(), Error> {
    let ctx = framework.serenity_context;
    let data = framework.user_data;

    match event {
        serenity::FullEvent::Ready { data_about_bot } => {
            println!(
                "✅ Conectado como {} (ID: {})",
                data_about_bot.user.name, data_about_bot.user.id
            );
            println!("📊 En {} servidor(es)", data_about_bot.guilds.len());
            println!("🎮 Comandos: /claim, /rank, /lol_champion, /valorant_team, /bienvenida");
            ctx.set_presence(
                Some(serenity::ActivityData::playing(
                    "/claim · elige rol en #bienvenida",
                )),
                serenity::OnlineStatus::Online,
            );
        }
        serenity::FullEvent::VoiceStateUpdate { old, new } => {
            track_voice(data, old.as_ref(), new)?;
        }
        serenity::FullEvent::Message { new_message } if data.enable_message_xp => {
            award_message_xp(data, new_message)?;
        }
        serenity::FullEvent::InteractionCreate {
            interaction: serenity::Interaction::Component(component),
        } if component.data.custom_id.starts_with("gate:") => {
            if let Err(err) = gate::on_component(&ctx.http, component).await {
                tracing::error!(%err, "bienvenida");
            }
        }
        _ => {}
    }
    Ok(())
}

fn track_voice(
    data: &Data,
    old: Option<&serenity::VoiceState>,
    new: &serenity::VoiceState,
) -> Result<(), Error> {
    let Some(guild_id) = new.guild_id else {
        return Ok(());
    };
    let before = old.and_then(|state| state.channel_id);
    let after = new.channel_id;
    let key = (guild_id.get(), new.user_id.get());
    let now = util::now_ts();
    let mut joins = util::lock(&data.voice_join);

    if before.is_none() && after.is_some() {
        joins.insert(key, now);
        return Ok(());
    }

    if before.is_some() && after.is_none() {
        let Some(start) = joins.remove(&key) else {
            return Ok(());
        };
        drop(joins);
        let db = util::lock(&data.db);
        db::add_voice_seconds(
            &db,
            util::snowflake(key.0),
            util::snowflake(key.1),
            now.saturating_sub(start),
        )?;
        return Ok(());
    }

    if before.is_some() && after.is_some() && before != after {
        let start = joins.insert(key, now);
        drop(joins);
        if let Some(start) = start {
            let db = util::lock(&data.db);
            db::add_voice_seconds(
                &db,
                util::snowflake(key.0),
                util::snowflake(key.1),
                now.saturating_sub(start),
            )?;
        }
    }
    Ok(())
}

fn award_message_xp(data: &Data, message: &serenity::Message) -> Result<(), Error> {
    if message.author.bot {
        return Ok(());
    }
    let Some(guild_id) = message.guild_id else {
        return Ok(());
    };
    let now = util::now_ts();
    let user_id = message.author.id.get();
    let mut last = util::lock(&data.last_msg);
    let previous = last.get(&user_id).copied().unwrap_or(0);
    if now - previous < 5 {
        return Ok(());
    }
    last.insert(user_id, now);
    drop(last);
    let db = util::lock(&data.db);
    db::add_xp(
        &db,
        util::snowflake(guild_id.get()),
        util::snowflake(user_id),
        1,
    )?;
    Ok(())
}
