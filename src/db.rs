use rusqlite::{params, Connection, OptionalExtension};

pub const XP_PER_MIN_VOICE: i64 = 5;
pub const XP_CLAIM_AMOUNT: i64 = 15;
pub const CLAIM_COOLDOWN_SEC: i64 = 300;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS user_stats (
    guild_id INTEGER,
    user_id  INTEGER,
    xp       INTEGER DEFAULT 0,
    level    INTEGER DEFAULT 1,
    voice_seconds INTEGER DEFAULT 0,
    last_claim_ts INTEGER DEFAULT 0,
    PRIMARY KEY (guild_id, user_id)
);
CREATE TABLE IF NOT EXISTS gate_message (
    guild_id INTEGER PRIMARY KEY,
    channel_id INTEGER NOT NULL,
    message_id INTEGER NOT NULL
);
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    pub xp: i64,
    pub level: i64,
    pub voice_seconds: i64,
    pub last_claim_ts: i64,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            xp: 0,
            level: 1,
            voice_seconds: 0,
            last_claim_ts: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimResult {
    Cooldown(i64),
    Claimed { xp: i64, level: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopRow {
    pub user_id: i64,
    pub level: i64,
    pub xp: i64,
    pub voice_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStats {
    pub users: i64,
    pub voice_seconds: i64,
    pub top_voice: Vec<(i64, i64)>,
}

pub fn open(
    path: &std::path::Path,
) -> Result<Connection, Box<dyn std::error::Error + Send + Sync>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    init(&conn)?;
    Ok(conn)
}

pub fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

pub fn get_stats(conn: &Connection, guild_id: i64, user_id: i64) -> rusqlite::Result<Stats> {
    let found = conn
        .query_row(
            "SELECT xp, level, voice_seconds, last_claim_ts
             FROM user_stats WHERE guild_id = ?1 AND user_id = ?2",
            params![guild_id, user_id],
            |row| {
                Ok(Stats {
                    xp: row.get(0)?,
                    level: row.get(1)?,
                    voice_seconds: row.get(2)?,
                    last_claim_ts: row.get(3)?,
                })
            },
        )
        .optional()?;

    if let Some(stats) = found {
        return Ok(stats);
    }

    conn.execute(
        "INSERT OR IGNORE INTO user_stats (guild_id, user_id) VALUES (?1, ?2)",
        params![guild_id, user_id],
    )?;
    Ok(Stats::default())
}

pub fn set_stats(
    conn: &Connection,
    guild_id: i64,
    user_id: i64,
    stats: &Stats,
) -> rusqlite::Result<()> {
    conn.execute(
        "REPLACE INTO user_stats(guild_id, user_id, xp, level, voice_seconds, last_claim_ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            guild_id,
            user_id,
            stats.xp,
            stats.level,
            stats.voice_seconds,
            stats.last_claim_ts
        ],
    )?;
    Ok(())
}

pub fn apply_levels(xp: &mut i64, level: &mut i64) {
    if *level < 1 {
        *level = 1;
    }
    while *xp >= *level * 100 {
        *xp -= *level * 100;
        *level += 1;
    }
}

pub fn add_xp(
    conn: &Connection,
    guild_id: i64,
    user_id: i64,
    amount: i64,
) -> rusqlite::Result<(i64, i64)> {
    let mut stats = get_stats(conn, guild_id, user_id)?;
    if amount > 0 {
        stats.xp += amount;
    }
    apply_levels(&mut stats.xp, &mut stats.level);
    set_stats(conn, guild_id, user_id, &stats)?;
    Ok((stats.xp, stats.level))
}

pub fn add_voice_seconds(
    conn: &Connection,
    guild_id: i64,
    user_id: i64,
    seconds: i64,
) -> rusqlite::Result<()> {
    let mut stats = get_stats(conn, guild_id, user_id)?;
    let seconds = seconds.max(0);
    stats.voice_seconds += seconds;
    stats.xp += (seconds / 60) * XP_PER_MIN_VOICE;
    apply_levels(&mut stats.xp, &mut stats.level);
    set_stats(conn, guild_id, user_id, &stats)
}

pub fn claim(
    conn: &Connection,
    guild_id: i64,
    user_id: i64,
    now: i64,
) -> rusqlite::Result<ClaimResult> {
    let mut stats = get_stats(conn, guild_id, user_id)?;
    let elapsed = now - stats.last_claim_ts;
    if elapsed < CLAIM_COOLDOWN_SEC {
        return Ok(ClaimResult::Cooldown(CLAIM_COOLDOWN_SEC - elapsed));
    }
    stats.xp += XP_CLAIM_AMOUNT;
    apply_levels(&mut stats.xp, &mut stats.level);
    stats.last_claim_ts = now;
    set_stats(conn, guild_id, user_id, &stats)?;
    Ok(ClaimResult::Claimed {
        xp: stats.xp,
        level: stats.level,
    })
}

pub fn top10(conn: &Connection, guild_id: i64) -> rusqlite::Result<Vec<TopRow>> {
    let mut stmt = conn.prepare(
        "SELECT user_id, level, xp, voice_seconds
         FROM user_stats WHERE guild_id = ?1
         ORDER BY level DESC, xp DESC LIMIT 10",
    )?;
    let rows = stmt.query_map(params![guild_id], |row| {
        Ok(TopRow {
            user_id: row.get(0)?,
            level: row.get(1)?,
            xp: row.get(2)?,
            voice_seconds: row.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn server_stats(conn: &Connection, guild_id: i64) -> rusqlite::Result<ServerStats> {
    let (users, voice): (i64, Option<i64>) = conn.query_row(
        "SELECT COUNT(*), SUM(voice_seconds) FROM user_stats WHERE guild_id = ?1",
        params![guild_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    let mut stmt = conn.prepare(
        "SELECT user_id, voice_seconds FROM user_stats
         WHERE guild_id = ?1 ORDER BY voice_seconds DESC LIMIT 5",
    )?;
    let top_voice = stmt
        .query_map(params![guild_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ServerStats {
        users,
        voice_seconds: voice.unwrap_or(0),
        top_voice,
    })
}

pub fn gate_message(conn: &Connection, guild_id: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    conn.query_row(
        "SELECT channel_id, message_id FROM gate_message WHERE guild_id = ?1",
        params![guild_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

pub fn set_gate_message(
    conn: &Connection,
    guild_id: i64,
    channel_id: i64,
    message_id: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO gate_message (guild_id, channel_id, message_id) VALUES (?1, ?2, ?3)
         ON CONFLICT(guild_id) DO UPDATE SET channel_id = excluded.channel_id, message_id = excluded.message_id",
        params![guild_id, channel_id, message_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        conn
    }

    #[test]
    fn new_user_starts_at_level_one() {
        let conn = memory();
        let stats = get_stats(&conn, 1, 2).unwrap();
        assert_eq!(stats, Stats::default());
    }

    #[test]
    fn claim_then_cooldown() {
        let conn = memory();
        let claimed = claim(&conn, 1, 2, 1_000).unwrap();
        assert_eq!(claimed, ClaimResult::Claimed { xp: 15, level: 1 });
        let again = claim(&conn, 1, 2, 1_100).unwrap();
        assert_eq!(again, ClaimResult::Cooldown(200));
    }

    #[test]
    fn xp_crosses_level_boundary() {
        let conn = memory();
        let (xp, level) = add_xp(&conn, 1, 2, 250).unwrap();
        assert_eq!((xp, level), (150, 2));
    }

    #[test]
    fn voice_xp_uses_whole_minutes_of_the_session() {
        let conn = memory();
        add_voice_seconds(&conn, 1, 2, 119).unwrap();
        let stats = get_stats(&conn, 1, 2).unwrap();
        assert_eq!(stats.voice_seconds, 119);
        assert_eq!(stats.xp, 5);
        assert_eq!(stats.level, 1);
    }

    #[test]
    fn gate_message_roundtrip() {
        let conn = memory();
        assert_eq!(gate_message(&conn, 1).unwrap(), None);
        set_gate_message(&conn, 1, 2, 3).unwrap();
        assert_eq!(gate_message(&conn, 1).unwrap(), Some((2, 3)));
        set_gate_message(&conn, 1, 4, 5).unwrap();
        assert_eq!(gate_message(&conn, 1).unwrap(), Some((4, 5)));
    }
}
