//! Playlist lifecycle commands modify current records, preserving unrelated concurrent fields.
use crate::library::{bump_browse_revision_tx, now_epoch_ms};
use crate::playlist_view::PlaylistSnapshot;
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistMutation {
    Rename { id: String, name: String },
    Copy { id: String, name: String },
    Delete { id: String },
}

pub fn edit_details(db:&TwilightDb,id:&str,revision:i64,name:&str,description:&str,reset_cover:bool)->DbResult<()>{
    let name=normalize_playlist_name(name)?;
    let description=description.trim();
    if description.chars().count()>500 {return Err(DbError::invalid_arg("歌单简介最多 500 字"))}
    db.write(|tx|{
        let now=now_epoch_ms();
        let before=crate::playlist_history::capture(tx,id)?;
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id<>?1 AND name=?2 AND name<>(SELECT name FROM playlists WHERE id=?1))",params![id,name],|r|r.get::<_,bool>(0))?{
            return Err(DbError::invalid_arg("已存在同名歌单"))
        }
        let saved=tx.execute("UPDATE playlists SET name=?3,description=?4,cover_ref=CASE WHEN ?5 THEN NULL ELSE cover_ref END,revision=revision+1,updated_at=?6 WHERE id=?1 AND revision=?2 AND kind IN ('manual','aggregate')",params![id,revision,name,description,reset_cover,now])?;
        if saved!=1{return Err(DbError::invalid_arg("歌单已变化或不可编辑，请重新打开"))}
        crate::playlist_history::record(tx,"编辑",vec![before])?;
        bump_browse_revision_tx(tx,"playlists",now)?;
        Ok(())
    })
}

impl PlaylistMutation {
    pub fn source_id(&self) -> &str {
        match self {
            Self::Rename { id, .. } | Self::Copy { id, .. } | Self::Delete { id } => id,
        }
    }
}

pub fn normalize_playlist_name(raw: &str) -> DbResult<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(DbError::invalid_arg("歌单名称不能为空"));
    }
    if name.encode_utf16().count() > 80 {
        return Err(DbError::invalid_arg("歌单名称不能超过 80 个字符"));
    }
    Ok(name)
}

fn cancelled(flag: Option<&AtomicBool>) -> DbResult<()> {
    if flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(DbError::invalid_arg("歌单操作已取消"));
    }
    Ok(())
}

/// Returns the affected/new ID. Deletion never touches media files, tracks or playback queues.
pub fn mutate_playlist(
    db: &TwilightDb,
    mutation: &PlaylistMutation,
    cancel: Option<&AtomicBool>,
) -> DbResult<String> {
    apply_mutation(db, mutation, cancel, false)
}

/// The shelf displays the default collection with the same confirm control as Electron.
/// Confirming it is an unchanged result, not a successful deletion or an editable error.
pub fn apply_shelf_mutation(
    db: &TwilightDb,
    mutation: &PlaylistMutation,
    cancel: Option<&AtomicBool>,
) -> DbResult<String> {
    apply_mutation(db, mutation, cancel, true)
}

fn apply_mutation(
    db: &TwilightDb,
    mutation: &PlaylistMutation,
    cancel: Option<&AtomicBool>,
    preserve_default: bool,
) -> DbResult<String> {
    cancelled(cancel)?;
    let name = match mutation {
        PlaylistMutation::Rename { name, .. } | PlaylistMutation::Copy { name, .. } => {
            Some(normalize_playlist_name(name)?)
        }
        _ => None,
    };
    let now = now_epoch_ms();
    db.write(|tx| {
        cancelled(cancel)?;
        let id=mutation.source_id();
        let current:Option<(String,String,bool)>=tx.query_row("SELECT name,kind,is_favorites_backing FROM playlists WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let (old_name,kind,favorites)=current.ok_or_else(||DbError::NotFound("原歌单已不存在，请关闭后重试".into()))?;
        if let Some(name)=&name {
            let duplicate:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?1 AND (kind='aggregate')=?2 AND id!=?3)",params![name,kind=="aggregate",id],|r|r.get(0))?;
            if duplicate {return Err(DbError::invalid_arg("已存在同名歌单"));}
        }
        let result=match mutation {
            PlaylistMutation::Rename{..}=>{
                let name=name.as_ref().expect("validated name");
                if name!=&old_name {
                    tx.execute("UPDATE playlists SET name=?2,revision=revision+1,updated_at=?3 WHERE id=?1",params![id,name,now])?;
                    bump_browse_revision_tx(tx,"playlists",now)?;
                }
                id.to_owned()
            }
            PlaylistMutation::Copy{..}=>{
                let target=format!("pl_{}",Uuid::new_v4());
                tx.execute("INSERT INTO playlists(id,name,kind,description,cover_ref,is_favorites_backing,aggregate_rule_json,external_source_path,revision,created_at,updated_at,metadata_json) SELECT ?1,?2,CASE WHEN kind='favorites' THEN 'manual' ELSE kind END,description,cover_ref,0,aggregate_rule_json,external_source_path,1,?3,?3,metadata_json FROM playlists WHERE id=?4",params![target,name,now,id])?;
                let mut read=tx.prepare("SELECT position,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json,entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;
                let mut rows=read.query([id])?;
                let mut insert=tx.prepare("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)")?;
                while let Some(row)=rows.next()? {
                    cancelled(cancel)?;
                    let external:Option<String>=row.get(7)?;
                    let entry_id=if external.is_some(){row.get::<_,String>(8)?}else{Uuid::new_v4().to_string()};
                    insert.execute(params![target,row.get::<_,i64>(0)?,entry_id,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,Option<String>>(5)?,row.get::<_,i64>(6)?,external])?;
                }
                drop(insert);drop(rows);drop(read);
                bump_browse_revision_tx(tx,"playlists",now)?;
                target
            }
            PlaylistMutation::Delete{..}=>{
                if favorites {return if preserve_default {Ok(id.to_owned())} else {Err(DbError::invalid_arg("默认收藏歌单不能删除"))};}
                let before=crate::playlist_history::capture(tx,id)?;
                tx.execute("DELETE FROM playlists WHERE id=?1",[id])?;
                crate::playlist_history::record(tx,"删除",vec![before])?;
                bump_browse_revision_tx(tx,"playlists",now)?;
                id.to_owned()
            }
        };
        cancelled(cancel)?;
        Ok(result)
    })
}

#[derive(Debug, Clone)]
pub struct PlaylistOrderIntent {
    pub playlist_id: String,
    pub selected_track_ids: HashSet<String>,
    /// Stable non-selected anchors in the original playlist order.
    pub following_entries: Vec<String>,
    identities: Vec<(String, String, String, String)>,
}

impl PlaylistOrderIntent {
    pub fn capture(
        db: &TwilightDb,
        view: &PlaylistSnapshot,
        ranges: &[(usize, usize)],
        to_end: bool,
    ) -> DbResult<Self> {
        let index = ranges
            .first()
            .map(|(start, _)| *start)
            .ok_or_else(|| DbError::invalid_arg("请先选择歌曲"))?;
        let (rows, _) = crate::playlist_view::context_rows(db, view, index, ranges)?;
        let selected_track_ids = rows.iter().map(|row| row.item.track_id.clone()).collect();
        let identities = rows
            .iter()
            .map(|row| {
                (
                    row.item.entry_id.clone(),
                    row.item.track_id.clone(),
                    row.item.source.clone(),
                    row.item.portable_path.clone(),
                )
            })
            .collect();
        // Front insertion is anchored to the original first surviving unselected occurrence.
        // Tail insertion follows all current entries, including concurrent additions.
        let following_entries = if to_end {
            Vec::new()
        } else {
            db.read(|conn|{
            let tx=conn.unchecked_transaction()?;
            crate::playlist_view::validate_snapshot(&tx,view)?;
            let entries={let mut stmt=tx.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;stmt.query_map([&view.playlist.id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?};
            tx.commit()?; Ok(entries)
        })?
        };
        Ok(Self {
            playlist_id: view.playlist.id.clone(),
            selected_track_ids,
            following_entries,
            identities,
        })
    }
    pub fn capture_drag(
        db: &TwilightDb,
        view: &PlaylistSnapshot,
        index: usize,
        ranges: &[(usize, usize)],
        target: usize,
    ) -> DbResult<Self> {
        let (selected, _) = crate::playlist_view::context_rows(db, view, index, ranges)?;
        let selected_track_ids = selected.iter().map(|r| r.item.track_id.clone()).collect();
        let identities = selected
            .iter()
            .map(|r| {
                (
                    r.item.entry_id.clone(),
                    r.item.track_id.clone(),
                    r.item.source.clone(),
                    r.item.portable_path.clone(),
                )
            })
            .collect();
        let following_entries = db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            crate::playlist_view::validate_snapshot(&tx, view)?;
            let source = view
                .entry_ids
                .get(index)
                .ok_or_else(|| DbError::invalid_arg("拖动源已变化"))?;
            let target = view
                .entry_ids
                .get(target)
                .ok_or_else(|| DbError::invalid_arg("拖动目标已变化"))?;
            let entries = {
                let mut q = tx.prepare(
                    "SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
                )?;
                q.query_map([&view.playlist.id], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            let a = entries
                .iter()
                .position(|k| k == source)
                .ok_or_else(|| DbError::invalid_arg("拖动源已移除"))?;
            let b = entries
                .iter()
                .position(|k| k == target)
                .ok_or_else(|| DbError::invalid_arg("拖动目标已移除"))?;
            let result = entries[b + usize::from(a < b)..].to_vec();
            tx.commit()?;
            Ok(result)
        })?;
        Ok(Self {
            playlist_id: view.playlist.id.clone(),
            selected_track_ids,
            following_entries,
            identities,
        })
    }
}

fn manual_playlist(tx: &Transaction<'_>, id: &str) -> DbResult<()> {
    let kind: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT kind,external_source_path FROM playlists WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (kind, external) = kind.ok_or_else(|| DbError::NotFound("歌单已被删除".into()))?;
    if !matches!(kind.as_str(), "manual" | "aggregate") || external.is_some() {
        return Err(DbError::invalid_arg("歌单类型已变化，请重新读取后重试"));
    }
    Ok(())
}

pub fn reorder_playlist(
    db: &TwilightDb,
    intent: &PlaylistOrderIntent,
    cancel: Option<&AtomicBool>,
) -> DbResult<bool> {
    cancelled(cancel)?;
    db.write(|tx| {
        cancelled(cancel)?;
        manual_playlist(tx,&intent.playlist_id)?;
        for(entry,id,source,path) in &intent.identities {
            let now:Option<(String,String,String)>=tx.query_row("SELECT track_id,source,portable_path FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",params![intent.playlist_id,entry],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            if now.is_some_and(|v|v!=(id.clone(),source.clone(),path.clone())) {return Err(DbError::invalid_arg("所选歌单条目已变化，请重新选择"));}
        }
        let rows={let mut stmt=tx.prepare("SELECT entry_id,track_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;stmt.query_map([&intent.playlist_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?};
        let picked=rows.iter().filter(|(_,id)|intent.selected_track_ids.contains(id)).map(|(entry,_)|entry.clone()).collect::<Vec<_>>();
        if picked.is_empty() {return Err(DbError::invalid_arg("所选歌曲已不在歌单中"));}
        let mut remaining=rows.iter().filter(|(_,id)|!intent.selected_track_ids.contains(id)).map(|(entry,_)|entry.clone()).collect::<Vec<_>>();
        let positions=remaining.iter().enumerate().map(|(i,id)|(id.as_str(),i)).collect::<std::collections::HashMap<_,_>>();
        let index=intent.following_entries.iter().find_map(|id|positions.get(id.as_str()).copied()).unwrap_or(remaining.len());
        remaining.splice(index..index,picked);
        if rows.iter().map(|(id,_)|id).eq(remaining.iter()) {return Ok(false);}
        for (index,id) in remaining.iter().enumerate() {
            cancelled(cancel)?;
            tx.execute("UPDATE playlist_items SET position=?1 WHERE playlist_id=?2 AND entry_id=?3",params![index as i64,intent.playlist_id,id])?;
        }
        let now=now_epoch_ms();
        tx.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",params![intent.playlist_id,now])?;
        bump_browse_revision_tx(tx,"playlists",now)?;
        cancelled(cancel)?;
        Ok(true)
    })
}
