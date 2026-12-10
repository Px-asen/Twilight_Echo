//! Version-fenced manual streaming enrichment of a local track. Playback identity and
//! file metadata stay on the existing writer; the extension payload is merged atomically.
use super::{TrackPatch, get_track_by_id_conn, now_epoch_ms, patch_track_tx};
use crate::{DbError, DbResult, TwilightDb, music_search::track_data};
use rusqlite::OptionalExtension;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};

const FIELDS: &[&str] = &[
    "artist",
    "album",
    "genre",
    "cover",
    "coverSource",
    "lyrics",
    "translatedLyrics",
    "lyricsSource",
    "translatedLyricsSource",
    "metadataMatch",
];

fn current(conn: &rusqlite::Connection, id: &str, version: i64) -> DbResult<super::TrackRecord> {
    let row = get_track_by_id_conn(conn, id)?
        .ok_or_else(|| DbError::NotFound("此曲目已不在曲库中".into()))?;
    if row.version != version {
        return Err(DbError::StaleRevision {
            expected: version,
            actual: row.version,
        });
    }
    if row.source != "local" {
        return Err(DbError::invalid_arg("只能匹配本地曲目的元数据"));
    }
    Ok(row)
}

pub fn read(db: &TwilightDb, id: &str, version: i64) -> DbResult<Value> {
    db.read(|conn| track_data(conn, &current(conn, id, version)?))
}

/// The live catalog match for a local queue occurrence. Only project the match:
/// the rest of the payload can contain embedded artwork or lyrics.
pub fn stored_match(db: &TwilightDb, id: &str) -> DbResult<Option<Value>> {
    db.read(|conn| {
        let raw: Option<String> = conn
            .prepare_cached("SELECT source_payload_json -> '$.metadataMatch' FROM track_ext WHERE track_id=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(raw.as_deref().map(serde_json::from_str).transpose()?.filter(Value::is_object))
    })
}

pub fn apply(
    db: &TwilightDb,
    id: &str,
    version: i64,
    fields: &Value,
    cancel: &AtomicBool,
) -> DbResult<()> {
    let fields = fields
        .as_object()
        .ok_or_else(|| DbError::invalid_arg("无效的元数据补丁"))?;
    for (key, value) in fields {
        if !FIELDS.contains(&key.as_str())
            || (!value.is_null()
                && if key == "metadataMatch" {
                    !value.is_object()
                } else {
                    !value.is_string()
                })
        {
            return Err(DbError::invalid_arg("元数据补丁包含无效字段"));
        }
    }
    let text = |key: &str| fields.get(key).and_then(Value::as_str).map(str::to_owned);
    let optional = |key: &str| fields.get(key).map(|v| v.as_str().map(str::to_owned));
    let patch = TrackPatch {
        expected_version: Some(version),
        artist: text("artist"),
        album: text("album"),
        genre: text("genre"),
        cover_ref: optional("cover"),
        cover_source: optional("coverSource"),
        ..Default::default()
    };
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(DbError::invalid_arg("元数据匹配已取消"))
        } else {
            Ok(())
        }
    };
    db.write(|tx| {
        check()?;
        current(tx, id, version)?;
        patch_track_tx(tx, id, &patch, Some(fields), now_epoch_ms())?;
        check()
    })
}

pub fn clear(db: &TwilightDb, id: &str, version: i64, cancel: &AtomicBool) -> DbResult<()> {
    apply(
        db,
        id,
        version,
        &Value::Object(Map::from_iter([("metadataMatch".into(), Value::Null)])),
        cancel,
    )
}
