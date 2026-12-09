//! Persisted catalog order, independent of update time and SQLite row allocation.
use crate::{DbError, DbResult, TwilightDb, library::bump_browse_revision_tx};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::HashSet;

pub fn ordered_ids(db: &TwilightDb) -> DbResult<Vec<String>> {
    db.read(ordered_ids_conn)
}

pub fn ordered_ids_conn(conn: &Connection) -> DbResult<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT p.id FROM playlists p JOIN playlist_catalog_order o ON o.playlist_id=p.id
         ORDER BY o.position,p.id",
    )?;
    Ok(statement
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Reorder the currently displayed catalog without moving deleted recovery slots.
/// An explicit native reorder takes ownership over subsequent source reorders.
pub fn reorder(
    db: &TwilightDb,
    expected: &[String],
    desired: &[String],
    now: i64,
) -> DbResult<bool> {
    db.write(|tx| {
        let current = ordered_ids_conn(tx)?;
        if current != expected {
            return Err(DbError::invalid_arg("歌单列表已变化，请重新读取后调整顺序"));
        }
        if current.len() != desired.len()
            || current.iter().collect::<HashSet<_>>() != desired.iter().collect::<HashSet<_>>()
        {
            return Err(DbError::invalid_arg("歌单顺序必须包含当前全部歌单"));
        }
        if current == desired {
            return Ok(false);
        }
        write_slots(tx, desired)?;
        tx.execute(
            "UPDATE legacy_playlist_order_baselines SET keep_local=1",
            [],
        )?;
        bump_browse_revision_tx(tx, "playlists", now)?;
        Ok(true)
    })
}

fn write_slots(tx: &Transaction<'_>, desired: &[String]) -> DbResult<()> {
    let mut statement = tx.prepare(
        "SELECT o.position FROM playlist_catalog_order o JOIN playlists p ON p.id=o.playlist_id
         ORDER BY o.position,p.id",
    )?;
    let slots = statement
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);
    if slots.len() != desired.len() {
        return Err(DbError::invalid_arg("歌单顺序与当前目录不一致"));
    }
    for (id, position) in desired.iter().zip(slots) {
        tx.execute(
            "UPDATE playlist_catalog_order SET position=?2 WHERE playlist_id=?1",
            params![id, position],
        )?;
    }
    Ok(())
}

fn document_ids(raw: &str) -> DbResult<Vec<String>> {
    let value: Vec<Value> = serde_json::from_str(raw)?;
    value
        .iter()
        .map(|doc| {
            doc["id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| DbError::Sync("原歌单顺序缺少 ID".into()))
        })
        .collect()
}

/// Run before replacing legacy_playlist_sources.document_json, after membership/header writes.
/// Relative ordering is compared with the last applied source baseline; native-only
/// playlists and deleted recovery slots retain their positions.
pub(crate) fn import_tx(tx: &Transaction<'_>, origin: &str, incoming: &[String]) -> DbResult<bool> {
    let previous: Option<String> = tx
        .query_row(
            "SELECT document_json FROM legacy_playlist_sources WHERE source_root=?1",
            [origin],
            |r| r.get(0),
        )
        .optional()?;
    let previous = previous.as_deref().map(document_ids).transpose()?;
    let baseline: Option<(String,bool)> = tx.query_row(
        "SELECT applied_order_json,keep_local FROM legacy_playlist_order_baselines WHERE source_root=?1",
        [origin], |r| Ok((r.get(0)?,r.get(1)?)),
    ).optional()?;
    let expected: Vec<String> = match &baseline {
        Some((raw, _)) => serde_json::from_str(raw)?,
        None => previous.clone().unwrap_or_default(),
    };
    let current = ordered_ids_conn(tx)?;
    let present: HashSet<_> = current.iter().collect();
    let expected_set: HashSet<_> = expected.iter().collect();
    let actual_known: Vec<_> = current
        .iter()
        .filter(|id| expected_set.contains(id))
        .collect();
    let expected_known: Vec<_> = expected.iter().filter(|id| present.contains(id)).collect();
    let keep_local =
        baseline.as_ref().is_some_and(|(_, keep)| *keep) || actual_known != expected_known;
    let source_changed = previous.as_deref() != Some(incoming);
    let mut changed = false;
    if source_changed && !keep_local {
        let desired: Vec<_> = incoming
            .iter()
            .filter(|id| present.contains(id))
            .cloned()
            .collect();
        let owned: HashSet<_> = desired.iter().collect();
        let mut next_owned = desired.iter();
        let next: Vec<String> = current
            .iter()
            .map(|id| {
                if owned.contains(id) {
                    next_owned.next().expect("matching source slots").clone()
                } else {
                    id.clone()
                }
            })
            .collect();
        if next != current {
            write_slots(tx, &next)?;
            changed = true;
        }
    }
    let applied = if keep_local { &expected } else { incoming };
    tx.execute(
        "INSERT INTO legacy_playlist_order_baselines(source_root,applied_order_json,keep_local)
         VALUES(?1,?2,?3) ON CONFLICT(source_root) DO UPDATE SET
         applied_order_json=excluded.applied_order_json,keep_local=excluded.keep_local",
        params![origin, serde_json::to_string(applied)?, keep_local],
    )?;
    Ok(changed)
}
