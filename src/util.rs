use poise::serenity_prelude as serenity;

pub fn is_forbidden(err: &serenity::Error) -> bool {
    match err {
        serenity::Error::Http(http_err) => http_err
            .status_code()
            .is_some_and(|code| code.as_u16() == 403),
        serenity::Error::Model(serenity::ModelError::InvalidPermissions { .. }) => true,
        _ => false,
    }
}

pub fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn snowflake(id: u64) -> i64 {
    id as i64
}

pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
