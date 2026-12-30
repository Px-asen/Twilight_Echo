//! Shared saved-playlist writes. Default favorites publish recording preferences
//! in the same transaction as membership, including snapshot-only provider tracks.
use crate::library::bump_browse_revision_tx;
use crate::{DbError, DbResult, PreferenceState, TwilightDb};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Append already-resolved source snapshots without reinterpreting their IDs as local tracks.
pub fn append_snapshots(db:&TwilightDb,id:&str,tracks:&[Value])->DbResult<usize> {
    db.write(|tx|append_tx(tx,id,tracks,crate::library::now_epoch_ms()))
}

pub(crate) fn effective_favorite_member(conn: &Connection, track: &Value) -> DbResult<bool> {
    let Some(key) = crate::music_search::favorite_key(conn, track, false)? else {
        return Ok(true);
    };
    let state: Option<String> = conn
        .query_row(
            "SELECT state FROM personal_preference_values WHERE target_key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(!matches!(state.as_deref(), Some("none" | "ban")))
}

fn effective_members(conn: &Connection) -> DbResult<Vec<Value>> {
    crate::music_search::favorite_members(conn)?
        .into_iter()
        .filter_map(|(_, v)| match effective_favorite_member(conn, &v) {
            Ok(true) => Some(Ok(v)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        })
        .collect()
}

/// Core's preferencesPlaylistsSave compares effective before/after recording keys.
/// A direct track key remains a compatibility mirror for the native player callers.
fn publish_favorites(
    tx: &Transaction<'_>,
    before: &[Value],
    added: &[Value],
    now: i64,
) -> DbResult<()> {
    let mut old_keys = HashSet::new();
    for v in before {
        if let Some(key) = crate::music_search::favorite_key(tx, v, false)? {
            old_keys.insert(key);
        }
    }
    let mut forced = HashSet::new();
    for v in added {
        if let Some(key) = crate::music_search::favorite_key(tx, v, true)? {
            forced.insert(key);
        }
    }
    let mut after = Vec::new();
    let mut new_keys = HashSet::new();
    for (_, v) in crate::music_search::favorite_members(tx)? {
        let key = crate::music_search::favorite_key(tx, &v, false)?;
        if key.as_ref().is_some_and(|k| forced.contains(k)) || effective_favorite_member(tx, &v)? {
            if let Some(key) = key {
                new_keys.insert(key);
            }
            after.push(v);
        }
    }
    let mut changed = false;
    for (keys, state, reason) in [
        (
            old_keys.difference(&new_keys).collect::<Vec<_>>(),
            PreferenceState::None,
            "playlist_unfavorite",
        ),
        (
            new_keys.difference(&old_keys).collect::<Vec<_>>(),
            PreferenceState::Favorite,
            "playlist_favorite",
        ),
    ] {
        for key in keys {
            let old: Option<String> = tx
                .query_row(
                    "SELECT state FROM personal_preference_values WHERE target_key=?1",
                    [key],
                    |r| r.get(0),
                )
                .optional()?;
            if old.as_deref() == Some(state.as_str())
                || (state == PreferenceState::None && old.as_deref() != Some("favorite"))
            {
                continue;
            }
            crate::music_preferences::store_value(tx, key, state, reason, now)?;
            changed = true;
        }
    }
    let mut affected = HashMap::new();
    let after_ids: HashSet<_> = after.iter().filter_map(|v| v["id"].as_str()).collect();
    for v in before.iter().chain(after.iter()).chain(added.iter()) {
        if let Some(id) = v["id"].as_str() {
            let favorite = match crate::music_search::favorite_key(tx, v, false)? {
                Some(key) => new_keys.contains(&key),
                None => after_ids.contains(id),
            };
            affected.insert(id.to_owned(), favorite);
        }
    }
    for (id, favorite) in affected {
        let state = if favorite {
            PreferenceState::Favorite
        } else {
            PreferenceState::None
        };
        let key = crate::personal::build_target_key("entity", "track", &id);
        let old: Option<String> = tx
            .query_row(
                "SELECT state FROM personal_preference_values WHERE target_key=?1",
                [&key],
                |r| r.get(0),
            )
            .optional()?;
        if old.as_deref() != Some(state.as_str())
            && (favorite || old.as_deref() == Some("favorite"))
        {
            crate::music_preferences::store_value(
                tx,
                &key,
                state,
                if favorite {
                    "playlist_favorite"
                } else {
                    "playlist_unfavorite"
                },
                now,
            )?;
            changed = true;
        }
        if tx.execute(
            "UPDATE tracks SET is_favorite=?2 WHERE id=?1 AND is_favorite<>?2",
            params![id, favorite],
        )? > 0
        {
            bump_browse_revision_tx(tx, "library", now)?;
        }
    }
    if changed {
        bump_browse_revision_tx(tx, "metadata", now)?;
        bump_browse_revision_tx(tx, "catalog", now)?;
    }
    Ok(())
}

pub(crate) fn target_by_name(tx: &Transaction<'_>, name: &str, now: i64) -> DbResult<String> {
    let name = crate::playlist_lifecycle::normalize_playlist_name(name)?;
    let existing:Option<String>=tx.query_row(
        "SELECT p.id FROM playlists p JOIN playlist_catalog_order o ON o.playlist_id=p.id WHERE p.name=?1 AND p.kind!='aggregate' ORDER BY o.position LIMIT 1",
        [&name],|r|r.get(0),
    ).optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = format!("pl_{}", uuid::Uuid::new_v4());
    tx.execute(
        "INSERT INTO playlists(id,name,kind,created_at,updated_at) VALUES(?1,?2,'manual',?3,?3)",
        params![id, name, now],
    )?;
    Ok(id)
}

fn kind(tx: &Connection, id: &str) -> DbResult<(String, bool)> {
    tx.query_row(
        "SELECT kind,is_favorites_backing FROM playlists WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound("歌单已移除，请重新选择".into()))
}

pub(crate) fn append_tx(
    tx: &Transaction<'_>,
    id: &str,
    tracks: &[Value],
    now: i64,
) -> DbResult<usize> {
    append_with_progress(tx, id, tracks, now, &|_| {})
}

pub(crate) fn append_with_progress(
    tx: &Transaction<'_>, id: &str, tracks: &[Value], now: i64, progress: &dyn Fn(usize),
) -> DbResult<usize> {
    let (kind, favorites) = kind(tx, id)?;
    if kind == "imported" {
        return crate::queue_external_playlist::append_with_progress(tx, id, tracks, now, progress);
    }
    if !matches!(kind.as_str(), "manual" | "aggregate") {
        return Err(DbError::invalid_arg("请选择可写歌单"));
    }
    let before = if favorites {
        effective_members(tx)?
    } else {
        vec![]
    };
    let mut pos: i64 = tx.query_row(
        "SELECT coalesce(max(position),-1)+1 FROM playlist_items WHERE playlist_id=?1",
        [id],
        |r| r.get(0),
    )?;
    let mut added = Vec::new();
    let mut count = 0;
    let mut changed = false;
    for (index,v) in tracks.iter().enumerate() {
        let tid = v["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DbError::invalid_arg("歌单曲目标识无效"))?;
        let source = crate::playlist_migration::track_source(tid, v);
        let path =
            crate::identity::normalize_portable_library_path(v["filePath"].as_str().unwrap_or(""));
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND track_id=?2)",
            params![id, tid],
            |r| r.get(0),
        )?;
        let revived = favorites
            && exists
            && !effective_favorite_member(tx, v)?
            && !added.iter().any(|x: &Value| x["id"] == v["id"]);
        if !exists {
            tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![id,pos,uuid::Uuid::new_v4().to_string(),tid,source,path,crate::identity::reverse_playlist_path(&path),v.to_string(),now])?;
            pos += 1;
            count += 1;
            changed = true;
            added.push(v.clone());
        } else {
            changed|=tx.execute("UPDATE playlist_items SET snapshot_json=?3,source=?4,portable_path=?5,portable_path_rev=?6 WHERE playlist_id=?1 AND track_id=?2 AND snapshot_json IS NULL",params![id,tid,v.to_string(),source,path,crate::identity::reverse_playlist_path(&path)])?>0;
            if revived {
                count += 1;
                changed = true;
                added.push(v.clone());
            }
        }
        progress(index+1);
    }
    if favorites && changed {
        publish_favorites(tx, &before, &added, now)?;
    }
    if changed {
        touch(tx, id, now)?;
    }
    Ok(count)
}

pub(crate) fn remove_tx(
    tx: &Transaction<'_>,
    id: &str,
    ids: &HashSet<String>,
    now: i64,
) -> DbResult<usize> {
    let (kind, favorites) = kind(tx, id)?;
    if !matches!(kind.as_str(), "manual" | "aggregate") {
        return Err(DbError::invalid_arg("当前歌单不可编辑"));
    }
    let before = if favorites {
        effective_members(tx)?
    } else {
        vec![]
    };
    let mut removed = 0;
    for track in ids {
        removed += tx.execute(
            "DELETE FROM playlist_items WHERE playlist_id=?1 AND track_id=?2",
            params![id, track],
        )?;
    }
    if removed > 0 {
        let entries = {
            let mut q = tx.prepare(
                "SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
            )?;
            q.query_map([id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (position, entry) in entries.into_iter().enumerate() {
            tx.execute(
                "UPDATE playlist_items SET position=?3 WHERE playlist_id=?1 AND entry_id=?2",
                params![id, entry, position],
            )?;
        }
        if favorites {
            publish_favorites(tx, &before, &[], now)?;
        }
        touch(tx, id, now)?;
    }
    Ok(removed)
}
fn touch(tx: &Transaction<'_>, id: &str, now: i64) -> DbResult<()> {
    tx.execute(
        "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
        params![id, now],
    )?;
    bump_browse_revision_tx(tx, "playlists", now)?;
    Ok(())
}
