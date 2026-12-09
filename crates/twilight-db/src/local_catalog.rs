//! Publish real local sources using the same aliases as the Electron music catalog.
//! A release/project can outlive every playable member: personal data addresses its stable ID.
mod projection;
mod scan_identity;
use crate::{
    DbError, DbResult, TwilightDb,
    library::{TrackRecord, bump_browse_revision_tx, get_track_by_id_conn, now_epoch_ms},
    music_search::track_data,
    playlist_migration::source_key,
};
use projection::publish;
pub(crate) fn version_project(
    tx: &rusqlite::Transaction<'_>,
    id: &str,
    title: &str,
) -> DbResult<()> {
    projection::project(tx, id, title, "", "manual")
}
use rusqlite::{Connection, OptionalExtension, Transaction, params};
pub(crate) use scan_identity::adopt_scanned_ids;
use scan_identity::sacd_slot;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackfillProgress {
    pub visited: usize,
    pub indexed: usize,
    pub complete: bool,
}

/// A committed cursor is independent of Electron's catalog_pending and cursor/revision state.
/// New scanned tracks are published at commit; subsequent boots only seek past this rowid.
pub fn backfill_batch(db: &TwilightDb, limit: usize) -> DbResult<BackfillProgress> {
    if !(1..=200).contains(&limit) {
        return Err(DbError::invalid_arg("目录补齐批量必须在 1–200 之间"));
    }
    db.write(|tx|{
        let cursor:i64=tx.query_row("SELECT row_cursor FROM native_catalog_progress WHERE id=1",[],|r|r.get(0))?;
        let mut st=tx.prepare("SELECT rowid_seq,id FROM tracks WHERE rowid_seq>?1 ORDER BY rowid_seq LIMIT ?2")?;
        let rows=st.query_map(params![cursor,limit+1],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
        drop(st);
        let complete=rows.len()<=limit;let batch=&rows[..limit.min(rows.len())];let mut indexed=0;
        let now=now_epoch_ms();
        for (_,id) in batch {
            let record=get_track_by_id_conn(tx,id)?.ok_or_else(||DbError::NotFound(id.clone()))?;
            if record.source!="local" {continue}
            let track=source_track(tx,&record)?;
            // An Electron library import owns its catalog IDs, even if that catalog is still pending.
            if track["__legacySynced"].as_bool()==Some(true) || track["__legacySynced"].as_i64()==Some(1) {continue}
            let Some(key)=publishable_key(&track,record.cue_sheet_key.is_some()||record.cue_start_sec.is_some(),record.sacd_iso_track.is_some())? else{continue};
            let complete_source:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_sources s
              JOIN catalog_memberships m ON m.source_id=s.id AND m.owner='local'
              JOIN catalog_entities e ON e.id=s.recording_id AND e.kind='recording'
              WHERE s.source_key=?1 AND s.track_id=?2 AND s.availability='indexed'
              AND (?3 OR EXISTS(SELECT 1 FROM catalog_release_projects p WHERE p.release_id=s.release_id)))",
              params![key,id,record.album.trim().is_empty()],|r|r.get(0))?;
            if !complete_source {indexed+=usize::from(publish(tx,&track,&key,now)?);}
        }
        if let Some((last,_))=batch.last(){tx.execute("UPDATE native_catalog_progress SET row_cursor=?1 WHERE id=1",[last])?;}
        if indexed>0{bump_browse_revision_tx(tx,"catalog",now)?;}
        Ok(BackfillProgress{visited:batch.len(),indexed,complete})
    })
}

fn source_track(tx: &Connection, record: &TrackRecord) -> DbResult<Value> {
    let mut track = track_data(tx, record)?;
    let raw: Option<String> = tx
        .query_row(
            "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
            [&record.id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let raw: Value = raw
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or(Value::Null);
    // A legacy audio projection sometimes has only a numeric SACD index. That
    // cannot identify the disc area; never promote the playback fallback to a catalog key.
    if raw.get("sacdSource").is_none()
        && let Some(o) = track.as_object_mut()
    {
        o.remove("sacdSource");
    }
    // Retain the original selector's property order and exact source path when they exist.
    if raw.get("cueRange").is_some() {
        track["cueRange"] = raw["cueRange"].clone();
    }
    if let Some(path) = raw["filePath"].as_str().filter(|p| {
        !p.is_empty()
            && p.replace('\\', "/")
                .eq_ignore_ascii_case(&record.portable_path.replace('\\', "/"))
    }) {
        track["filePath"] = json!(path);
    }
    if let Some(id) = record.album_key.strip_prefix("id:") {
        track["albumId"] = json!(id)
    }
    track["albumArtist"] = json!(record.album_artist);
    track["releaseDate"] = json!(record.release_date);
    track["genre"] = json!(record.genre);
    track["discNumber"] = json!(record.disc_number);
    track["trackNumber"] = json!(record.track_number);
    track["addedAt"] = json!(record.added_at);
    if track.get("size").is_none() {
        track["size"] = json!(
            tx.query_row(
                "SELECT size FROM physical_files WHERE file_key=?1",
                [&record.file_key],
                |r| r.get::<_, i64>(0)
            )
            .optional()?
            .unwrap_or(0)
        );
    }
    Ok(track)
}
fn publishable_key(track: &Value, cue: bool, sacd: bool) -> DbResult<Option<String>> {
    let text = |key: &str| track[key].as_str().unwrap_or("");
    if text("source") != "local" || text("filePath").is_empty() {
        return Ok(None);
    }
    if text("id").is_empty() || text("id").encode_utf16().count() > 8192 {
        return Err(DbError::invalid_arg("无效的本地曲目身份"));
    }
    if (sacd || !track["subTrack"].is_null())
        && !track["subTrack"]
            .as_str()
            .is_some_and(|s| s.contains('?') && sacd_slot(s).is_some())
    {
        return Ok(None);
    }
    if cue || track["cueRange"].is_object() {
        let range = &track["cueRange"];
        let Some((start, end)) = range["startSeconds"]
            .as_f64()
            .zip(range["endSeconds"].as_f64())
        else {
            return Ok(None);
        };
        if start < 0.
            || end <= start
            || ![
                "pregapSeconds",
                "virtualPregapSeconds",
                "sourcePregapSeconds",
            ]
            .iter()
            .all(|k| range[k].as_f64().is_some_and(|x| x >= 0.))
        {
            return Ok(None);
        }
    }
    let key = source_key(track)?;
    if key.encode_utf16().count() > 16384 {
        return Err(DbError::invalid_arg("本地来源身份过长"));
    }
    Ok(Some(key))
}

pub(crate) fn index_committed(
    tx: &Transaction<'_>,
    ids: impl Iterator<Item = impl AsRef<str>>,
    now: i64,
) -> DbResult<()> {
    let mut changed = false;
    for id in ids {
        let Some(record) = get_track_by_id_conn(tx, id.as_ref())? else {
            continue;
        };
        if record.source != "local" {
            continue;
        }
        let track = source_track(tx, &record)?;
        if let Some(key) = publishable_key(
            &track,
            record.cue_sheet_key.is_some() || record.cue_start_sec.is_some(),
            record.sacd_iso_track.is_some(),
        )? {
            changed |= publish(tx, &track, &key, now)?;
        }
    }
    if changed {
        bump_browse_revision_tx(tx, "catalog", now)?;
    }
    Ok(())
}

fn offline(tx: &Transaction<'_>, id: &str, keep: Option<&str>) -> DbResult<usize> {
    tx.execute("INSERT OR IGNORE INTO catalog_state SELECT 'membership_added:'||s.id,'unknown' FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id WHERE m.owner='local' AND s.provider='local' AND s.track_id=?1",[id])?;
    let n=tx.execute("DELETE FROM catalog_memberships WHERE owner='local' AND source_id IN(SELECT id FROM catalog_sources WHERE provider='local' AND track_id=?1 AND source_key IS NOT ?2)",params![id,keep])?;
    Ok(n+tx.execute("UPDATE catalog_sources SET availability='missing' WHERE provider='local' AND track_id=?1 AND source_key IS NOT ?2 AND availability<>'missing'",params![id,keep])?)
}
pub(crate) fn retire(tx: &Transaction<'_>, ids: &[String], now: i64) -> DbResult<()> {
    let mut n = 0;
    for id in ids {
        n += offline(tx, id, None)?;
        n += tx.execute("DELETE FROM catalog_pending WHERE track_id=?1", [id])?;
    }
    if n > 0 {
        bump_browse_revision_tx(tx, "catalog", now)?;
    }
    Ok(())
}
pub(crate) fn retire_all_local_tracks(tx: &Transaction<'_>, now: i64) -> DbResult<()> {
    tx.execute("INSERT OR IGNORE INTO catalog_state SELECT 'membership_added:'||s.id,'unknown' FROM catalog_sources s
        JOIN catalog_memberships m ON m.source_id=s.id AND m.owner='local'
        JOIN tracks t ON t.id=s.track_id WHERE t.source='local' AND s.provider='local'",[])?;
    let mut n=tx.execute("DELETE FROM catalog_memberships WHERE owner='local' AND source_id IN
        (SELECT s.id FROM catalog_sources s JOIN tracks t ON t.id=s.track_id WHERE t.source='local' AND s.provider='local')",[])?;
    n+=tx.execute("UPDATE catalog_sources SET availability='missing' WHERE provider='local' AND availability<>'missing' AND track_id IN(SELECT id FROM tracks WHERE source='local')",[])?;
    n += tx.execute(
        "DELETE FROM catalog_pending WHERE track_id IN(SELECT id FROM tracks WHERE source='local')",
        [],
    )?;
    if n > 0 {
        bump_browse_revision_tx(tx, "catalog", now)?;
    }
    Ok(())
}
