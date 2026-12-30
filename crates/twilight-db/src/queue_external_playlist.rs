//! Queue additions use imported-playlist occurrences, including literal duplicates.
use crate::{
    DbError, DbResult,
    identity::{normalize_portable_library_path, reverse_playlist_path},
    library::bump_browse_revision_tx,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// The caller resolves and fences the queue occurrence in this same transaction.
/// Preserve the latest imported document, invalidate old matching jobs, and keep
/// its refresh lineage so a later source refresh can detect this local edit.
pub fn append_tx(tx: &Transaction<'_>, id: &str, snapshot: &Value, now: i64) -> DbResult<usize> {
    append_many_tx(tx, id, std::slice::from_ref(snapshot), now)
}

/// The experience removes every imported occurrence matching the selected track,
/// preserving the source-refresh lineage and invalidating old matching work.
pub fn remove_track(db:&crate::TwilightDb,view:&crate::playlist_view::PlaylistSnapshot,track_id:&str)->DbResult<usize> {
    db.write(|tx|{
        crate::playlist_view::validate_snapshot(tx,view)?;
        if view.playlist.kind!="imported" {return Err(DbError::invalid_arg("当前不是导入歌单"))}
        let id=&view.playlist.id;
        let removed=tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND (entry_id=?2 OR json_extract(external_entry_json,'$.resolution.track.id')=?2)",params![id,track_id])?;
        if removed==0{return Ok(0)}
        finish_removal(tx,id,crate::library::now_epoch_ms())?;
        Ok(removed)
    })
}

pub(crate) fn remove_entries_tx(tx:&Transaction<'_>,id:&str,entries:&[String],now:i64)->DbResult<()> {
    let n=tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id IN (SELECT value FROM json_each(?2))",params![id,serde_json::to_string(entries)?])?;
    if n==0 || n!=entries.len(){return Err(DbError::invalid_arg("所选导入条目已变化"))}
    finish_removal(tx,id,now)
}

fn finish_removal(tx:&Transaction<'_>,id:&str,now:i64)->DbResult<()> {
        let raw:String=tx.query_row("SELECT metadata_json FROM playlists WHERE kind='imported' AND id=?1",[id],|r|r.get(0))?;
        let mut metadata:Value=serde_json::from_str(&raw)?;
        let imported=metadata["imported"].as_object_mut().ok_or_else(||DbError::invalid_arg("导入歌单来源记录不完整"))?;
        let generation=imported.get("generation").and_then(Value::as_str).ok_or_else(||DbError::invalid_arg("导入歌单缺少匹配版本"))?.to_owned();
        let membership=imported.get("membershipRevision").and_then(Value::as_u64).filter(|n|*n<9_007_199_254_740_991).ok_or_else(||DbError::invalid_arg("导入歌单成员版本无效"))?;
        if imported.get("refreshGeneration").is_none_or(Value::is_null){imported.insert("refreshGeneration".into(),generation.into());}
        imported.insert("generation".into(),uuid::Uuid::new_v4().to_string().into());
        imported.insert("membershipRevision".into(),(membership+1).into());
        imported.insert("locallyEdited".into(),true.into());
        let entries={let mut s=tx.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;s.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?};
        for (position,entry) in entries.into_iter().enumerate(){tx.execute("UPDATE playlist_items SET position=?3,external_entry_json=json_set(external_entry_json,'$.position',?3) WHERE playlist_id=?1 AND entry_id=?2",params![id,entry,position])?;}
        tx.execute("UPDATE playlists SET metadata_json=?2,revision=revision+1,updated_at=?3 WHERE id=?1",params![id,metadata.to_string(),now])?;
        bump_browse_revision_tx(tx,"playlists",now)?;Ok(())
}

pub(crate) fn append_many_tx(
    tx: &Transaction<'_>,
    id: &str,
    snapshots: &[Value],
    now: i64,
) -> DbResult<usize> {
    append_with_progress(tx,id,snapshots,now,&|_|{})
}

pub(crate) fn append_with_progress(tx:&Transaction<'_>,id:&str,snapshots:&[Value],now:i64,progress:&dyn Fn(usize))->DbResult<usize>{
    if snapshots.is_empty() {
        return Ok(0);
    }
    let header: Option<(i64, String)> = tx
        .query_row(
            "SELECT revision,metadata_json FROM playlists WHERE id=?1 AND kind='imported'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (revision, raw) =
        header.ok_or_else(|| DbError::invalid_arg("导入歌单已移除或类型已变化，请重新选择"))?;
    let mut metadata: Value = serde_json::from_str(&raw)?;
    let imported = metadata["imported"]
        .as_object_mut()
        .ok_or_else(|| DbError::invalid_arg("导入歌单来源记录不完整"))?;
    let generation = imported
        .get("generation")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| DbError::invalid_arg("导入歌单缺少匹配版本"))?
        .to_owned();
    let membership = imported
        .get("membershipRevision")
        .and_then(Value::as_u64)
        .filter(|n| *n < 9_007_199_254_740_991)
        .ok_or_else(|| DbError::invalid_arg("导入歌单成员版本无效"))?;
    let count: usize = tx.query_row(
        "SELECT count(*) FROM playlist_items WHERE playlist_id=?1",
        [id],
        |r| r.get(0),
    )?;
    if snapshots.len() > 20_000usize.saturating_sub(count) {
        return Err(DbError::Capacity("歌单超过 20,000 条上限".into()));
    }
    let mut additions = Vec::with_capacity(snapshots.len());
    for (offset, snapshot) in snapshots.iter().enumerate() {
        if !snapshot.is_object() {
            return Err(DbError::invalid_arg("队列歌曲快照不是对象"));
        }
        let track_id = snapshot["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DbError::invalid_arg("队列歌曲缺少标识"))?;
        let source = crate::playlist_migration::track_source(track_id, snapshot);
        let mut original = json!({});
        for key in ["title", "artist", "album", "duration", "isrc"] {
            if let Some(value) = snapshot.get(key).filter(|v| !v.is_null()) {
                original[key] = value.clone();
            }
        }
        let entry = json!({
            "entryId": uuid::Uuid::new_v4().to_string(),
            "position": count + offset,
            "revision": 0,
            "original": original,
            "manualBinding": snapshot,
            "resolution": {
                "state": if source == "local" { "local" } else { "streaming" },
                "track": snapshot
            }
        });
        let (track_id, stored, source) = crate::playlist_migration::import_entry_snapshot(&entry)?;
        let path = normalize_portable_library_path(stored["filePath"].as_str().unwrap_or(""));
        additions.push((entry, track_id, stored, source, path));
    }
    if imported.get("refreshGeneration").is_none_or(Value::is_null) {
        imported.insert("refreshGeneration".into(), generation.into());
    }
    imported.insert("generation".into(), uuid::Uuid::new_v4().to_string().into());
    imported.insert("membershipRevision".into(), (membership + 1).into());
    imported.insert("locallyEdited".into(), true.into());
    // withExternalMembership in the source also normalizes existing positions.
    let positions = {
        let mut statement = tx.prepare(
            "SELECT entry_id,position,json_extract(external_entry_json,'$.position')
             FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
        )?;
        statement
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, usize>(1)?,
                    r.get::<_, Option<usize>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (position, (entry_id, old, embedded)) in positions.into_iter().enumerate() {
        if old != position || embedded != Some(position) {
            tx.execute(
                "UPDATE playlist_items SET position=?3,external_entry_json=json_set(external_entry_json,'$.position',?3)
                 WHERE playlist_id=?1 AND entry_id=?2",
                params![id,entry_id,position],
            )?;
        }
    }
    for (offset, (entry, track_id, stored, source, path)) in additions.into_iter().enumerate() {
        tx.execute(
        "INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![id,count+offset,entry["entryId"].as_str(),track_id,source,path,reverse_playlist_path(&path),stored.to_string(),now,entry.to_string()],
      )?;
        progress(offset+1);
    }
    let written = tx.execute(
        "UPDATE playlists SET metadata_json=?2,revision=revision+1,updated_at=?3
         WHERE id=?1 AND kind='imported' AND revision=?4 AND metadata_json=?5",
        params![id, metadata.to_string(), now, revision, raw],
    )?;
    if written != 1 {
        return Err(DbError::invalid_arg("导入歌单已变化，请重新读取后重试"));
    }
    bump_browse_revision_tx(tx, "playlists", now)?;
    Ok(snapshots.len())
}
