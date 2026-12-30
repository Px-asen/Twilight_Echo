//! Stable saved-playlist occurrence selections. These operations never grant new file access or
//! resolve a provider URL: an absent library row retains its own original playback snapshot.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, get_browse_revision_conn, now_epoch_ms},
    personal::PlaylistRecord,
    playlist_view::{self, PlaylistRow, PlaylistSnapshot},
    queue::QueueInsertItem,
};
use rusqlite::{Connection, Transaction, params};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[derive(Clone, Debug)]
pub struct Members {
    pub playlist_id: String,
    pub clicked: usize,
    pub tracks: Arc<[PlaylistRow]>,
    pub uses_selection: bool,
    pub playlists_revision: i64,
    view: PlaylistSnapshot,
    snapshots: Arc<[Value]>,
}
#[derive(Clone, Debug)]
pub enum Edit {
    Remove,
    Add(String),
    Move(String),
}
impl Members {
    pub fn capture(
        db: &TwilightDb,
        view: &PlaylistSnapshot,
        index: usize,
        ranges: &[(usize, usize)],
    ) -> DbResult<Self> {
        if view.aggregate.is_some() || !matches!(view.playlist.kind.as_str(), "manual" | "aggregate") {
            return Err(DbError::invalid_arg("请先展开全部音源"));
        }
        Self::from_view(db, view, index, ranges)
    }

    /// Capture exactly the matched occurrences in display order. Do not turn a
    /// placeholder into a playable track or remove it as part of a move.
    pub fn capture_imported(db: &TwilightDb, id: &str, revision: i64, keys: &[String]) -> DbResult<Self> {
        let (mut view, _) = crate::external_import::playable(db, id, None)?;
        if view.playlist.revision != revision {
            return Err(DbError::invalid_arg("歌单已更新，请重新选择"));
        }
        let mut available: HashSet<_> = view.entry_ids.iter().collect();
        let ordered: Vec<_> = keys.iter().filter(|k| available.remove(*k)).cloned().collect();
        if ordered.is_empty() {
            return Err(DbError::invalid_arg("所选条目尚未匹配音源"));
        }
        let n = ordered.len();
        view.entry_ids = ordered.into();
        Self::from_view(db, &view, 0, &[(0, n)])
    }

    pub(crate) fn imported(&self) -> bool {
        self.view.playlist.kind == "imported"
    }

    fn from_view(db: &TwilightDb, view: &PlaylistSnapshot, index: usize, ranges: &[(usize,usize)]) -> DbResult<Self> {
        let (rows, uses_selection) = playlist_view::context_rows(db, view, index, ranges)?;
        let clicked = rows
            .iter()
            .position(|r| r.item.entry_id == view.entry_ids[index])
            .ok_or_else(|| DbError::invalid_arg("所选歌曲已变化"))?;
        let snapshots = db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            playlist_view::validate_snapshot(&tx, view)?;
            let result = rows
                .iter()
                .map(|row| snapshot(&tx, row))
                .collect::<DbResult<Vec<_>>>()?;
            tx.commit()?;
            Ok(result)
        })?;
        Ok(Self {
            playlist_id: view.playlist.id.clone(),
            clicked,
            tracks: rows.into(),
            uses_selection,
            playlists_revision: crate::library::get_browse_revision(db, "playlists")?,
            view: view.clone(),
            snapshots: snapshots.into(),
        })
    }
    pub fn queue(&self) -> DbResult<Vec<QueueInsertItem>> {
        Ok(self
            .snapshots
            .iter()
            .map(|value| QueueInsertItem {
                track_id: value["id"].as_str().unwrap_or_default().to_owned(),
                snapshot_json: Some(value.to_string()),
            })
            .collect())
    }
    pub fn snapshots(&self) -> DbResult<Vec<Value>> {
        Ok(self.snapshots.to_vec())
    }
    pub fn destinations(&self, db: &TwilightDb) -> DbResult<Vec<PlaylistRecord>> {
        let mut rows: Vec<_> = crate::personal::list_playlists(db)?
            .into_iter()
            .filter(|p| matches!(p.kind.as_str(), "manual" | "aggregate" | "imported"))
            .collect();
        let order: HashMap<_, _> = crate::playlist_order::ordered_ids(db)?
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        rows.sort_by_key(|p| order.get(&p.id).copied().unwrap_or(usize::MAX));
        Ok(rows)
    }
    pub fn edit(&self, db: &TwilightDb, action: Edit) -> DbResult<usize> {
        self.edit_cancellable(db, action, None)
    }
    pub fn edit_cancellable(
        &self,
        db: &TwilightDb,
        action: Edit,
        cancel: Option<&AtomicBool>,
    ) -> DbResult<usize> {
        let check = || {
            if cancel.is_some_and(|v| v.load(Ordering::Acquire)) {
                Err(DbError::invalid_arg("歌单操作已取消"))
            } else {
                Ok(())
            }
        };
        let now = now_epoch_ms();
        db.write(|tx| {
            check()?;
            let (tracks, source_ids) = self.current_with_ids(tx)?;
            let target = match &action {
                Edit::Remove => None,
                Edit::Add(id) | Edit::Move(id) => Some(id),
            };
            let mut before=Vec::new();
            if !matches!(action,Edit::Add(_)){
                before.push(crate::playlist_history::capture(tx,&self.playlist_id)?);
            }
            let added = if let Some(target) = target {
                if *target == self.playlist_id && matches!(action, Edit::Move(_)) {
                    return Err(DbError::invalid_arg("请选择其他目标歌单"));
                }
                before.push(crate::playlist_history::capture(tx,target)?);
                crate::playlist_membership::append_tx(tx, target, &tracks, now)?
            } else {
                0
            };
            if matches!(action, Edit::Add(_)) {
                check()?;
                if added>0 {crate::playlist_history::record(tx,"添加",before)?;}
                return Ok(added);
            }
            // The source relation can hold a retired ID even though playback and
            // Add use its resolved library recording. Remove the stored relation.
            let removed =
                crate::playlist_membership::remove_tx(tx, &self.playlist_id, &source_ids, now)?;
            check()?;
            crate::playlist_history::record(tx,if target.is_some(){"移动"}else{"移除"},before)?;
            Ok(removed)
        })
    }
    pub fn aggregate(
        &self,
        db: &TwilightDb,
        target: Option<&str>,
        name: &str,
        cancel: &AtomicBool,
    ) -> DbResult<(String, usize)> {
        let target = crate::browse_actions::AggregateTarget::capture(db, target, name)?;
        let rows = db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let rows = self.current(&tx)?;
            tx.commit()?;
            Ok(rows)
        })?;
        target.append(db, rows.into_iter().map(Ok), cancel)
    }
    pub fn create(
        &self,
        db: &TwilightDb,
        name: &str,
        cancel: Option<&AtomicBool>,
    ) -> DbResult<(String, usize)> {
        let check = || {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                Err(DbError::invalid_arg("创建歌单已取消"))
            } else {
                Ok(())
            }
        };
        check()?;
        db.write(|tx| {
            check()?;
            let tracks = self.current(tx)?;
            let now = now_epoch_ms();
            let id = crate::playlist_membership::target_by_name(tx, name, now)?;
            let added = crate::playlist_membership::append_tx(tx, &id, &tracks, now)?;
            check()?;
            Ok((id, added))
        })
    }
    /// Re-read surviving selected occurrences in the source's latest order. A concurrent
    /// deletion stays deleted, while a changed identity cannot silently replace a selection.
    pub(crate) fn current(&self, tx: &Transaction<'_>) -> DbResult<Vec<Value>> {
        if self.imported() {
            playlist_view::validate_snapshot(tx, &self.view)?;
            return self.snapshots();
        }
        Ok(self.current_with_ids(tx)?.0)
    }
    fn current_with_ids(&self, tx: &Transaction<'_>) -> DbResult<(Vec<Value>, HashSet<String>)> {
        editable(tx, &self.playlist_id)?;
        let selected: HashMap<_, _> = self
            .tracks
            .iter()
            .map(|r| (r.item.entry_id.as_str(), &r.item))
            .collect();
        let mut read = tx.prepare("SELECT entry_id,track_id,source,portable_path FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;
        let rows = read
            .query_map([&self.playlist_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut ids = Vec::new();
        let mut source_ids = HashSet::new();
        for (entry, id, source, path) in rows {
            if let Some(old) = selected.get(entry.as_str()) {
                if old.track_id != id || old.source != source || old.portable_path != path {
                    return Err(DbError::invalid_arg("所选歌单条目已变化，请重新选择"));
                }
                source_ids.insert(id);
                ids.push(entry);
            }
        }
        if ids.is_empty() {
            return Err(DbError::invalid_arg("所选歌单条目已移除，请重新选择"));
        }
        let mut view = self.view.clone();
        if let Some(r) = &view.manual_resolution
            && ids.iter().any(|id| r.replacements.contains_key(id))
            && (crate::library::get_browse_revision_conn(tx, "library")? != view.library_revision
                || crate::library::get_browse_revision_conn(tx, "metadata")?
                    != view.metadata_revision
                || crate::music_search::read_versions(tx)?.0 != r.stamp)
        {
            return Err(DbError::invalid_arg("重新定位的音源已变化，请重新选择"));
        }
        view.entry_ids = ids.into();
        let mut result = Vec::with_capacity(view.entry_ids.len());
        for start in (0..view.entry_ids.len()).step_by(200) {
            for (_, row) in playlist_view::read_rows_conn(tx, &view, start..start + 200)? {
                result.push(snapshot(tx, &row)?);
            }
        }
        Ok((result, source_ids))
    }
}
fn snapshot(conn: &Connection, row: &PlaylistRow) -> DbResult<Value> {
    if let Some(track) = &row.track {
        return crate::music_search::track_data(conn, track);
    }
    let item = row.queue_item()?;
    Ok(serde_json::from_str(
        item.snapshot_json.as_deref().unwrap_or("{}"),
    )?)
}
fn editable(tx: &Transaction<'_>, id: &str) -> DbResult<()> {
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND kind IN ('manual','aggregate') AND external_source_path IS NULL)",[id],|r|r.get::<_,bool>(0))?{return Err(DbError::invalid_arg("歌单已移除或归外部来源管理"))}
    Ok(())
}
fn touch(tx: &Transaction<'_>, id: &str, now: i64) -> DbResult<()> {
    tx.execute(
        "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
        params![id, now],
    )?;
    Ok(())
}
fn compact(tx: &Transaction<'_>, id: &str) -> DbResult<()> {
    let mut q = tx.prepare(
        "SELECT entry_id,position FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
    )?;
    let rows = q
        .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (i, (entry, pos)) in rows.into_iter().enumerate() {
        if i as i64 != pos {
            tx.execute(
                "UPDATE playlist_items SET position=?1 WHERE playlist_id=?2 AND entry_id=?3",
                params![i as i64, id, entry],
            )?;
        }
    }
    Ok(())
}
// Source replacement is global in the Electron product; a playlist store revision fences the
// entire edit, while each imported occurrence also receives its own matching revision.
pub fn replace_reference(
    db: &TwilightDb,
    expected: i64,
    old: &str,
    snapshot: &Value,
) -> DbResult<usize> {
    let next = snapshot["id"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| DbError::invalid_arg("缺少替换歌曲标识"))?;
    let src = crate::playlist_migration::track_source(next, snapshot);
    let path = crate::identity::normalize_portable_library_path(
        snapshot["filePath"].as_str().unwrap_or(""),
    );
    let rev_path = crate::identity::reverse_playlist_path(&path);
    let raw = snapshot.to_string();
    let now = now_epoch_ms();
    db.write(|tx|{
   if get_browse_revision_conn(tx,"playlists")?!=expected{return Err(DbError::invalid_arg("歌单已更新，请重新选择播放来源"));}
   if old.is_empty()||next==old{return Ok(0);}
   let lists={let mut q=tx.prepare("SELECT DISTINCT p.id,p.kind FROM playlists p JOIN playlist_items i ON p.id=i.playlist_id WHERE i.track_id=?1 OR (p.kind='imported' AND json_extract(i.external_entry_json,'$.manualBinding.id')=?1)")?;
     q.query_map([old],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?};
   let mut changed=0;
   for (id,kind) in lists{
     let mut modified=false;
     if kind=="imported"{
       let entries={let mut q=tx.prepare("SELECT entry_id,external_entry_json FROM playlist_items WHERE playlist_id=?1 AND (track_id=?2 OR json_extract(external_entry_json,'$.manualBinding.id')=?2)")?;q.query_map(params![id,old],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?};
       for(k,entry)in entries{let mut e:Value=serde_json::from_str(&entry)?;
         if e["manualBinding"].is_object() && e["manualBinding"]["id"]!=old || (e["manualBinding"]["id"]!=old && e["resolution"]["track"]["id"]!=old){continue;}
         if e["manualBinding"].is_object(){e["manualBinding"]=snapshot.clone();}
         e["revision"]=(e["revision"].as_i64().unwrap_or(0)+1).into();e["resolution"]["state"]=if src=="local"{"local".into()}else{"streaming".into()};e["resolution"]["track"]=snapshot.clone();
         tx.execute("UPDATE playlist_items SET track_id=?3,source=?4,portable_path=?5,portable_path_rev=?6,snapshot_json=?7,external_entry_json=?8 WHERE playlist_id=?1 AND entry_id=?2",params![id,k,next,src,path,rev_path,raw,e.to_string()])?;modified=true;
       }
     }else{
       let rows={let mut q=tx.prepare("SELECT entry_id,track_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;q.query_map([&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?};
       let mut ids=HashSet::new();let mut dropped=false;
       for(k,tid)in rows{let new=if tid==old{next}else{&tid};
          if !ids.insert(new.to_owned()){tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",params![id,k])?;dropped=true;}
          else if new==next{tx.execute("UPDATE playlist_items SET track_id=?3,source=?4,portable_path=?5,portable_path_rev=?6,snapshot_json=?7 WHERE playlist_id=?1 AND entry_id=?2",params![id,k,next,src,path,rev_path,raw])?;}
       }
       if dropped{compact(tx,&id)?;}modified=true;
     }
     if modified{touch(tx,&id,now)?;changed+=1;}
   }
   if changed>0{bump_browse_revision_tx(tx,"playlists",now)?;}Ok(changed)
 })
}
#[path = "manual_view.rs"]
mod projection;
pub use projection::open_view;

/// Existing label-based callers retain their entry point, with the source sort semantics.
pub fn open_projection(
    db: &TwilightDb,
    id: &str,
    query: &crate::playlist_view::PlaylistQuery,
    label: &str,
) -> DbResult<PlaylistSnapshot> {
    let Some((key, order)) = label
        .strip_prefix("manual:")
        .and_then(|v| v.split_once(':'))
    else {
        return crate::playlist_view::open_playlist(db, id, query);
    };
    let state = crate::album_view::AlbumViewState::normalize_playlist(
        &serde_json::json!({"sortKey":key,"sortDirection":order}),
    );
    projection::open_view(db, id, query, &state)
}
