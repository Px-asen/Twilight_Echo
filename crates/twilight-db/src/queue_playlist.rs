//! Add the displayed queue occurrence to a manual playlist in one fenced transaction.
use crate::library::now_epoch_ms;
use crate::playlist_membership::effective_favorite_member;
use crate::{DbError, DbResult, TwilightDb, queue::QueueEntryView};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub count: usize,
    pub contains: bool,
}

/// The source picker follows the persisted document order, not last-modified time.
pub fn destinations(db: &TwilightDb, track_id: &str) -> DbResult<Vec<Destination>> {
    db.read(|conn| {
        let mut statement=conn.prepare("SELECT p.id,p.name,(SELECT count(*) FROM playlist_items i WHERE i.playlist_id=p.id),EXISTS(SELECT 1 FROM playlist_items i WHERE i.playlist_id=p.id AND CASE WHEN p.kind='imported' THEN i.entry_id ELSE i.track_id END=?1) FROM playlists p WHERE (p.kind IN ('manual','imported') OR (p.kind='aggregate' AND p.external_source_path IS NULL))")?;
        let mut rows:Vec<Destination>=statement.query_map([track_id],|r|Ok(Destination{id:r.get(0)?,name:r.get(1)?,count:r.get(2)?,contains:r.get(3)?}))?.collect::<rusqlite::Result<_>>()?;
        drop(statement);
        let order = crate::playlist_order::ordered_ids_conn(conn)?
            .into_iter().enumerate().map(|(position, id)| (id, position))
            .collect::<std::collections::HashMap<_, _>>();
        rows.sort_by_key(|row| order.get(&row.id).copied().unwrap_or(usize::MAX));
        let favorites:Option<String>=conn.query_row("SELECT id FROM playlists WHERE is_favorites_backing=1",[],|r|r.get(0)).optional()?;
        if let Some(row)=rows.iter_mut().find(|r|Some(&r.id)==favorites.as_ref()) {
            let members=crate::music_search::favorite_members(conn)?;
            row.count=0;row.contains=false;
            for (_,member) in members {
                if effective_favorite_member(conn,&member)? {
                    row.count+=1;
                    row.contains|=member["id"].as_str()==Some(track_id);
                }
            }
        }
        Ok(rows)
    })
}

pub fn snapshot(conn: &rusqlite::Connection, entry: &QueueEntryView) -> DbResult<Value> {
    let mut value = entry
        .snapshot_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_else(|| serde_json::json!({}));
    if !value.is_object() {
        return Err(DbError::invalid_arg("队列歌曲快照不是对象"));
    }
    if let Some(track) = &entry.track {
        let mut local = crate::music_search::track_data(conn, track)?;
        // Keep queue-specific subtrack/range and provider fields when a row is library-backed.
        for (key, v) in value.as_object().unwrap() {
            local[key] = v.clone();
        }
        value = local;
    }
    value["id"] = entry.track_id.clone().into();
    value["queueEntryId"] = entry.entry_id.clone().into();
    Ok(value)
}

pub fn append(
    db: &TwilightDb,
    queue_id: &str,
    revision: i64,
    entry_id: &str,
    playlist_id: Option<&str>,
    create_name: &str,
) -> DbResult<(String, usize)> {
    db.write(|tx| {
        let queue = crate::queue::get_queue_snapshot_conn(tx, queue_id)?;
        if queue.revision != revision {
            return Err(DbError::StaleRevision {
                expected: revision,
                actual: queue.revision,
            });
        }
        let position: Option<usize> = tx
            .query_row(
                "SELECT position FROM queue_entries WHERE queue_id=?1 AND entry_id=?2",
                params![queue_id, entry_id],
                |r| r.get(0),
            )
            .optional()?;
        let position = position.ok_or_else(|| DbError::NotFound("所选队列条目已移除".into()))?;
        let entry = crate::queue::load_queue_entries_range(tx, queue_id, position, 1)?
            .into_iter()
            .next()
            .ok_or_else(|| DbError::NotFound("所选队列条目已移除".into()))?;
        let value = snapshot(tx, &entry)?;
        let now = now_epoch_ms();
        let id = match playlist_id {
            Some(id) => id.to_owned(),
            None => crate::playlist_membership::target_by_name(tx, create_name, now)?,
        };
        let added = crate::playlist_membership::append_tx(tx, &id, &[value], now)?;
        Ok((id, added))
    })
}
