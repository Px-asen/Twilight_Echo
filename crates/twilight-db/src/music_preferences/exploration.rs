//! Personal organization on the exact source artist or work selected in exploration.
use super::*;

fn selected(c: &Connection, id: &str, kind: &str) -> DbResult<PreferenceDetail> {
    if !matches!(kind, "artist" | "work") {
        return Err(DbError::invalid_arg("请选择具体人物或作品"));
    }
    let detail = read_kind(c, id, kind)?;
    if kind == "artist"
        && detail.scope == "entity"
        && !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM music_exploration_refs WHERE entity_id=?1)",
            [id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(DbError::invalid_arg("请先确认艺人身份，再设置艺人偏好"));
    }
    Ok(detail)
}

pub fn detail(db: &TwilightDb, id: &str, kind: &str) -> DbResult<PreferenceDetail> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let result = selected(&tx, id, kind)?;
        tx.commit()?;
        Ok(result)
    })
}

pub fn set(
    db: &TwilightDb,
    id: &str,
    kind: &str,
    token: &PreferenceToken,
    state: PreferenceState,
    now: i64,
) -> DbResult<PreferenceDetail> {
    if !(0..=9_007_199_254_740_991).contains(&now) {
        return Err(DbError::invalid_arg("偏好写入时间无效"));
    }
    db.write(|tx| {
        let current = selected(tx, id, kind)?;
        verify(token, &current.token)?;
        store_value(
            tx,
            &current.token.target_key,
            state,
            if state == PreferenceState::None {
                "clear"
            } else {
                "set"
            },
            now,
        )?;
        selected(tx, id, kind)
    })
}
