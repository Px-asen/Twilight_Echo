//! Recover original Electron bookmarks from the retained document, including profiles
//! where the old importer had projected only trackId/title/position into SQLite.
use crate::{DbResult, TwilightDb};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};
const RECEIPT: &str = "migration:bookmark-document-v2";

pub fn recover(db: &TwilightDb) -> DbResult<()> {
    let pending=db.read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM app_kv_domains d WHERE d.domain='playback_bookmarks' AND NOT EXISTS(SELECT 1 FROM app_kv_domains m WHERE m.domain=?1 AND m.revision=d.revision))",[RECEIPT],|r|r.get::<_,bool>(0))?))?;
    if pending {
        db.write(merge_pending)?;
    }
    // The old GPUI writer used the same local:path for whole files and
    // segmented snapshots. Absence of today's CUE rows is not proof of the old
    // bookmark's owner. A recovered per-UUID original document takes priority.
    let legacy_local = "track_id GLOB 'local:*' AND note IN ('manual','resume','')";
    let has_local = db.read(|c| {
        Ok(c.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM bookmarks WHERE {legacy_local})"),
            [],
            |r| r.get::<_, bool>(0),
        )?)
    })?;
    if has_local {
        db.write(|tx|{tx.execute(&format!("UPDATE bookmarks SET note=json_object('kind',CASE WHEN note='resume' THEN 'resume' ELSE 'manual' END,'unresolvedSourceKey',track_id) WHERE {legacy_local}"),[])?;Ok(())})?;
    }

    Ok(())
}
pub(crate) fn merge_pending(tx: &Transaction<'_>) -> DbResult<()> {
    let raw=tx.query_row("SELECT revision,payload_json,updated_at FROM app_kv_domains WHERE domain='playback_bookmarks'",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).optional()?;
    let Some((revision, raw, now)) = raw else {
        return Ok(());
    };
    let value: Value = serde_json::from_str(&raw)?;
    let doc = value.get("data").unwrap_or(&value);
    let Some(arr) = doc
        .get("bookmarks")
        .or_else(|| doc.get("items"))
        .and_then(Value::as_array)
        .or_else(|| doc.as_array())
    else {
        return Ok(());
    };
    let receipt: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain=?1",
            [RECEIPT],
            |r| r.get(0),
        )
        .optional()?;
    let mut seen = receipt
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()?
        .and_then(|v| v["seen"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect::<std::collections::BTreeSet<_>>();
    for b in arr {
        let Some(id) = b["id"].as_str() else { continue };
        let tid = b["trackId"].as_str();
        let explicit = b["trackKey"].as_str().filter(|s| !s.is_empty());
        if seen.contains(id) {
            let newly_proven=explicit.is_some() && tx.query_row("SELECT EXISTS(SELECT 1 FROM bookmarks WHERE id=?1 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.unresolvedSourceKey')=track_id)",[id],|r|r.get::<_,bool>(0))?;
            if !newly_proven {
                continue;
            }
        }
        let Some(key) = explicit.or(tid) else {
            continue;
        };
        let Some(pos) = b["positionSeconds"]
            .as_f64()
            .or_else(|| b["position"].as_f64())
            .or_else(|| b["positionSec"].as_f64())
        else {
            continue;
        };
        let label = b["label"]
            .as_str()
            .or_else(|| b["title"].as_str())
            .unwrap_or("");
        let from_old = b["title"].as_str().unwrap_or("");
        let old_pos = b["position"]
            .as_f64()
            .or_else(|| b["positionSec"].as_f64())
            .unwrap_or(0.);
        let original_note = b["note"].as_str().unwrap_or("");
        let stamp = |v: &Value| -> DbResult<i64> {
            if let Some(ms) = v.as_i64() {
                return Ok(ms);
            }
            Ok(tx.query_row(
                "SELECT coalesce(round((julianday(?1)-2440587.5)*86400000),?2)",
                params![v.as_str(), now],
                |r| r.get::<_, f64>(0),
            )? as i64)
        };
        let mut note =
            json!({"kind":if b["kind"]=="resume"{"resume"}else{"manual"},"bookmarkKeyVersion":2});
        for field in ["trackId", "title", "artist", "createdAt", "updatedAt"] {
            if let Some(v) = b.get(field) {
                note[field] = v.clone()
            }
        }
        if explicit.is_none() {
            note["unresolvedSourceKey"] = key.into();
        }
        // Native user edits win. The old projection is identifiable by the
        // archived bookmark UUID, raw track ID and original unstructured note.
        tx.execute("INSERT INTO bookmarks(id,track_id,title,position_sec,note,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
          ON CONFLICT(id) DO UPDATE SET track_id=excluded.track_id,note=excluded.note,
            title=CASE WHEN bookmarks.title=?9 THEN excluded.title ELSE bookmarks.title END,
            position_sec=CASE WHEN bookmarks.position_sec=?10 THEN excluded.position_sec ELSE bookmarks.position_sec END,
            created_at=excluded.created_at,updated_at=CASE WHEN bookmarks.title=?9 AND bookmarks.position_sec=?10 THEN excluded.updated_at ELSE bookmarks.updated_at END
          WHERE (bookmarks.track_id=?8 AND bookmarks.note=?11) OR json_extract(CASE WHEN json_valid(bookmarks.note) THEN bookmarks.note END,'$.unresolvedSourceKey')=bookmarks.track_id",params![id,key,label,pos,note.to_string(),stamp(&b["createdAt"])?,stamp(&b["updatedAt"])?,tid,from_old,old_pos,original_note])?;
        seen.insert(id.to_string());
    }
    if let Some(threshold) = doc["longTrackResumeSeconds"].as_u64() {
        tx.execute("INSERT OR IGNORE INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES('backup:bookmark-threshold',1,?1,?2)",params![threshold.to_string(),now])?;
    }
    tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,?2,?4,?3) ON CONFLICT(domain) DO UPDATE SET revision=excluded.revision,payload_json=excluded.payload_json,updated_at=excluded.updated_at",params![RECEIPT,revision,now,json!({"seen":seen}).to_string()])?;
    Ok(())
}
