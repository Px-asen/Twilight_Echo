//! Store tempo against the physical recording, not just the current queue slot.
//! Keep provider/tag metadata and derived analysis separate.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{self, TrackRecord, bump_browse_revision_tx, get_track_by_id_conn, now_epoch_ms},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub id: String,
    pub path: String,
    row: i64,
    key: String,
    stamp: (i64, i64),
}
pub struct Source {
    pub recording: Recording,
    pub analysis: Option<Value>,
    pub tag: Option<f64>,
}
pub fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.replace('\\', "/")
            .eq_ignore_ascii_case(&b.replace('\\', "/"))
    } else {
        a == b
    }
}
fn stamp(c: &Connection, key: &str) -> DbResult<Option<(i64, i64)>> {
    Ok(c.query_row(
        "SELECT size,mtime_ms FROM physical_files WHERE file_key=?1",
        [key],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?)
}
fn row_for_source(c: &Connection, id: &str, path: &str) -> DbResult<Option<TrackRecord>> {
    if let Some(row) = get_track_by_id_conn(c, id)? {
        return Ok(same_path(&row.portable_path, path).then_some(row));
    }
    let sql = "SELECT id FROM tracks WHERE portable_path=?1 COLLATE NOCASE
             AND source='local' ORDER BY rowid_seq LIMIT 1";
    let alias: Option<String> = c
        .query_row(sql, [path.replace('\\', "/")], |r| r.get(0))
        .optional()?;
    match alias {
        Some(id) => Ok(get_track_by_id_conn(c, &id)?.filter(|r| same_path(&r.portable_path, path))),
        None => Ok(None),
    }
}
pub fn source(db: &TwilightDb, id: &str, path: &str) -> DbResult<Option<Source>> {
    db.read(|c| {
        let Some(row) = row_for_source(c, id, path)? else {
            return Ok(None);
        };
        let Some(stamp) = stamp(c, &row.file_key)? else {
            return Ok(None);
        };
        let raw = crate::music_search::track_data(c, &row)?;
        let recording = Recording {
            id: row.id,
            path: row.portable_path,
            row: row.rowid_seq,
            key: row.file_key,
            stamp,
        };
        Ok(Some(Source {
            analysis: raw
                .get("bpmAnalysis")
                .filter(|v| v["bpm"].as_f64().is_some_and(|b| b > 0.))
                .cloned(),
            tag: raw["bpm"].as_f64(),
            recording,
        }))
    })
}
fn publish(tx: &Transaction<'_>, ids: &[&str], now: i64) -> DbResult<()> {
    for id in ids {
        tx.execute(
            "UPDATE tracks SET version=version+1,updated_at=?2 WHERE id=?1",
            params![id, now],
        )?;
    }
    crate::local_catalog::index_committed(tx, ids.iter(), now)?;
    bump_browse_revision_tx(tx, "metadata", now)?;
    bump_browse_revision_tx(tx, "library", now)?;
    Ok(())
}
/// False means the recording changed during the analysis or another result won.
pub fn save(db: &TwilightDb, r: &Recording, analysis: &Value) -> DbResult<bool> {
    if analysis["source"] != "analyzed"
        || !analysis["bpm"]
            .as_f64()
            .is_some_and(|v| v > 0. && v.is_finite())
        || !analysis["confidence"].is_number()
        || !analysis["analyzedAt"].is_string()
        || !analysis["algorithmVersion"].is_u64()
    {
        return Err(DbError::InvalidArgument("无效的 BPM 分析结果".into()));
    }
    db.write(|tx| save_recording(tx, r, analysis))
}
fn save_recording(tx: &Transaction<'_>, r: &Recording, analysis: &Value) -> DbResult<bool> {
    let Some(current) = library::get_track_by_id_conn(tx, &r.id)? else {
        return Ok(false);
    };
    if current.rowid_seq != r.row
        || current.file_key != r.key
        || !same_path(&r.path, &current.portable_path)
        || stamp(tx, &r.key)? != Some(r.stamp)
    {
        return Ok(false);
    }
    let existing: Option<String> = tx
        .query_row(
            "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
            [&r.id],
            |v| v.get(0),
        )
        .optional()?
        .flatten();
    let mut data: Value = existing
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_else(|| serde_json::json!({}));
    if !data.is_object() {
        return Err(DbError::InvalidArgument("歌曲来源记录不是对象".into()));
    }
    if data["bpmAnalysis"]["bpm"].as_f64().is_some_and(|v| v > 0.) {
        return Ok(data["bpmAnalysis"] == *analysis);
    }
    data["bpmAnalysis"] = analysis.clone();
    tx.execute(
        "INSERT INTO track_ext(track_id,source_payload_json) VALUES(?1,?2)
        ON CONFLICT(track_id) DO UPDATE SET source_payload_json=excluded.source_payload_json",
        params![r.id, data.to_string()],
    )?;
    publish(tx, &[r.id.as_str()], now_epoch_ms())?;
    Ok(true)
}
/// Clear derived analysis, never the embedded/tagged BPM or other provider fields.
pub fn clear(db: &TwilightDb) -> DbResult<usize> {
    db.write(|tx|{
        let mut stmt=tx.prepare("SELECT track_id FROM track_ext WHERE json_valid(source_payload_json)
            AND json_type(source_payload_json,'$.bpmAnalysis')='object'")?;
        let ids=stmt.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
        drop(stmt);
        for id in &ids {
            tx.execute("UPDATE track_ext SET source_payload_json=json_remove(source_payload_json,'$.bpmAnalysis')
                WHERE track_id=?1",[id])?;
        }
        if !ids.is_empty(){publish(tx,&ids.iter().map(String::as_str).collect::<Vec<_>>(),now_epoch_ms())?;}
        Ok(ids.len())
    })
}
