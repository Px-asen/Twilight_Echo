//! Artist profiles change preferences only for the exact confirmed person on screen.
use super::*;
fn artist(c: &Connection, id: &str, target: &str) -> DbResult<PreferenceDetail> {
    let d = super::read_kind(c, id, "artist")?;
    if d.scope != "identity"
        || d.token.target_key != crate::personal::build_target_key("identity", "artist", target)
    {
        return Err(DbError::invalid_arg("人物身份已变化，请重新读取偏好"));
    }
    Ok(d)
}
pub fn detail(db: &TwilightDb, id: &str, target: &str) -> DbResult<PreferenceDetail> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let d = artist(&tx, id, target)?;
        tx.commit()?;
        Ok(d)
    })
}
pub fn set(
    db: &TwilightDb,
    id: &str,
    target: &str,
    token: &PreferenceToken,
    value: PreferenceState,
    now: i64,
) -> DbResult<PreferenceDetail> {
    db.write(|tx| {
        let before = artist(tx, id, target)?;
        verify(token, &before.token)?;
        store_value(
            tx,
            &before.token.target_key,
            value,
            if value == PreferenceState::None {
                "clear"
            } else {
                "set"
            },
            now,
        )?;
        artist(tx, id, target)
    })
}
