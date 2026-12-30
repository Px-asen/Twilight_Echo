//! Saved playlist operations. The storage kind is retained for old clients; grouping is a view.
use crate::{
    DbError, DbResult, TwilightDb,
    library::now_epoch_ms,
    manual_members::Members,
    playlist_membership::{append_with_progress, target_by_name},
    playlist_view::{PlaylistSnapshot, validate_snapshot},
};
use rusqlite::{Connection, Transaction, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub imported: bool,
    pub size: usize,
    pub recent: bool,
}

pub fn destinations(db: &TwilightDb) -> DbResult<Vec<Destination>> {
    db.read(|conn|{
        let mut stmt=conn.prepare("SELECT p.id,p.name,p.kind,(SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id=p.id),
            json_extract(p.metadata_json,'$.lastAddedAt') AS recent
            FROM playlists p LEFT JOIN playlist_catalog_order o ON o.playlist_id=p.id
            WHERE ((p.kind IN ('manual','aggregate') AND p.external_source_path IS NULL) OR p.kind='imported')
            AND NOT p.is_favorites_backing ORDER BY recent DESC,o.position,p.id")?;
        Ok(stmt.query_map([],|r|Ok(Destination{id:r.get(0)?,name:r.get(1)?,imported:r.get::<_,String>(2)?=="imported",
            size:r.get(3)?,recent:r.get::<_,Option<i64>>(4)?.is_some()}))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

pub fn overlap(db: &TwilightDb, tracks: &[Value]) -> DbResult<HashMap<String, usize>> {
    let ids: HashSet<_> = tracks.iter().filter_map(|t| t["id"].as_str()).collect();
    db.read(|conn|{
        let mut hits=HashMap::new();
        let mut stmt=conn.prepare("SELECT playlist_id,COUNT(DISTINCT COALESCE(json_extract(external_entry_json,'$.resolution.track.id'),track_id))
            FROM playlist_items WHERE COALESCE(json_extract(external_entry_json,'$.resolution.track.id'),track_id) IN (SELECT value FROM json_each(?1)) GROUP BY playlist_id")?;
        for row in stmt.query_map([serde_json::to_string(&ids)?],|r|Ok((r.get(0)?,r.get(1)?)))?{
            let (id,n)=row?; hits.insert(id,n);
        }
        Ok(hits)
    })
}

#[derive(Clone, Debug)]
pub enum Target {
    Existing(String),
    New(String),
}

fn editable(conn: &Connection, id: &str) -> DbResult<()> {
    if !conn.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND kind IN ('manual','aggregate') AND external_source_path IS NULL AND NOT is_favorites_backing)",[id],|r|r.get::<_,bool>(0))?{
        return Err(DbError::invalid_arg("歌单不可编辑或已移除"));
    }
    Ok(())
}

pub fn set_grouped(db: &TwilightDb, view: &PlaylistSnapshot, group: bool) -> DbResult<()> {
    db.write(|tx|{
        validate_snapshot(tx,view)?;
        let id=&view.playlist.id;
        editable(tx,id)?;
        let now=now_epoch_ms();
        tx.execute("UPDATE playlists SET metadata_json=json_set(metadata_json,'$.groupRecordings',json(?2)),revision=revision+1,updated_at=?3 WHERE id=?1",
            params![id,group.to_string(),now])?;
        crate::library::bump_browse_revision_tx(tx,"playlists",now)?;
        Ok(())
    })
}

/// One transaction per destination. A move removes only the captured occurrences.
pub fn save(
    db: &TwilightDb,
    target: &Target,
    tracks: &[Value],
    members: Option<&Members>,
    moving: bool,
) -> DbResult<(String, usize)> {
    save_with_progress(db,target,tracks,members,moving,&|_|{})
}

/// Progress covers processed entries, not committed rows. Only the return value
/// confirms a write, including both sides of a move.
pub fn save_with_progress(
    db:&TwilightDb, target:&Target, tracks:&[Value], members:Option<&Members>,
    moving:bool, progress:&(dyn Fn(usize) + Sync),
) -> DbResult<(String,usize)> {
    db.write(|tx|{
        let now=now_epoch_ms();
        let id=match target{
            Target::Existing(id)=>id.clone(),
            Target::New(name)=>{
                let name=crate::playlist_lifecycle::normalize_playlist_name(name)?;
                if tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?1)",[&name],|r|r.get::<_,bool>(0))?{
                    return Err(DbError::invalid_arg("已有同名歌单，请直接选择或更换名称"));
                }
                target_by_name(tx,&name,now)?
            }
        };
        let imported=tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND kind='imported')",[&id],|r|r.get::<_,bool>(0))?;
        if !imported {editable(tx,&id)?;}
        if members.is_some_and(|m|m.playlist_id==id){return Err(DbError::invalid_arg("请选择其他歌单"))}
        if let Some(m)=members{
            let current=m.current(tx)?;
            if current.len()!=m.tracks.len(){return Err(DbError::invalid_arg("所选歌曲已变化，请重新选择"))}
            if tracks!=m.snapshots()? {return Err(DbError::invalid_arg("选区已变化"))}
        }
        let rows=tracks;
        if rows.is_empty(){return Err(DbError::invalid_arg("未选择歌曲"))}
        let mut seen=HashSet::new();
        if imported {
            let mut stmt=tx.prepare("SELECT COALESCE(json_extract(external_entry_json,'$.resolution.track.id'),track_id) FROM playlist_items WHERE playlist_id=?1")?;
            for key in stmt.query_map([&id],|r|r.get::<_,String>(0))?{seen.insert(key?);}
        }
        let mut unique=Vec::new();
        for track in rows {
            let key=track["id"].as_str().filter(|k|!k.is_empty()).ok_or_else(||DbError::invalid_arg("歌曲缺少标识"))?;
            if seen.insert(key.to_owned()){unique.push(track.clone());}
        }
        let mut before=Vec::new();
        if moving && let Some(m)=members {
            before.push(crate::playlist_history::capture(tx,&m.playlist_id)?);
        }
        before.push(crate::playlist_history::capture(tx,&id)?);
        let skipped=rows.len()-unique.len();
        progress(skipped);
        let added=append_with_progress(tx,&id,&unique,now,&|n|progress(skipped+n))?;
        if moving {
            let m=members.ok_or_else(||DbError::invalid_arg("无法移动来源歌曲"))?;
            if m.imported() {
                let ids:Vec<_>=m.tracks.iter().map(|r|r.item.entry_id.clone()).collect();
                crate::queue_external_playlist::remove_entries_tx(tx,&m.playlist_id,&ids,now)?;
            } else {
                editable(tx,&m.playlist_id)?;
                remove_entries(tx,&m.playlist_id,m.tracks.iter().map(|r|r.item.entry_id.as_str()),now)?;
            }
        }
        tx.execute("UPDATE playlists SET metadata_json=json_set(metadata_json,'$.lastAddedAt',?2) WHERE id=?1",params![id,now])?;
        if added>0 || moving {
            crate::playlist_history::record(tx,if moving{"移动"}else{"添加"},before)?;
        }
        Ok((id,added))
    })
}

pub fn remove_imported(db:&TwilightDb,id:&str,revision:i64,keys:&[String])->DbResult<()> {
    db.write(|tx|{
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE kind='imported' AND id=?1 AND revision=?2)",params![id,revision],|r|r.get::<_,bool>(0))? {
            return Err(DbError::invalid_arg("导入歌单已更新，请重新选择"));
        }
        let before=crate::playlist_history::capture(tx,id)?;
        crate::queue_external_playlist::remove_entries_tx(tx,id,keys,now_epoch_ms())?;
        crate::playlist_history::record(tx,"移除",vec![before])
    })
}

fn remove_entries<'a>(
    tx: &Transaction<'_>,
    id: &str,
    entries: impl Iterator<Item = &'a str>,
    now: i64,
) -> DbResult<()> {
    for entry in entries {
        if tx.execute(
            "DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",
            params![id, entry],
        )? != 1
        {
            return Err(DbError::invalid_arg("条目已变化，请重新选择"));
        }
    }
    let kept = tx
        .prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (pos, entry) in kept.iter().enumerate() {
        tx.execute(
            "UPDATE playlist_items SET position=?3 WHERE playlist_id=?1 AND entry_id=?2",
            params![id, entry, pos],
        )?;
    }
    tx.execute(
        "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
        params![id, now],
    )?;
    crate::library::bump_browse_revision_tx(tx, "playlists", now)?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Duplicate {
    pub entry: String,
    pub label: String,
    pub exact: bool,
}

pub fn duplicates(db: &TwilightDb, view: &PlaylistSnapshot) -> DbResult<Vec<Duplicate>> {
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;
        validate_snapshot(&tx,view)?;
        let id=&view.playlist.id;
        editable(&tx,id)?;
        let mut stmt=tx.prepare("SELECT i.entry_id,i.source,i.track_id,i.portable_path,
            COALESCE(json_extract(i.snapshot_json,'$.title'),t.title,i.track_id),
            COALESCE(json_extract(i.snapshot_json,'$.artist'),t.artist,''),
            json_extract(i.snapshot_json,'$.cueRange'),json_extract(i.snapshot_json,'$.subTrack')
            FROM playlist_items i LEFT JOIN tracks t ON i.track_id=t.id WHERE i.playlist_id=?1 ORDER BY i.position")?;
        let mut rows=stmt.query([id])?;
        let mut seen=HashSet::new();
        let mut names=HashSet::new();
        let mut out=vec![];
        while let Some(r)=rows.next()? {
            let source:String=r.get(1)?;
            let tid:String=r.get(2)?;
            let title:String=r.get(4)?;
            let artist:String=r.get(5)?;
            let exact=!tid.is_empty()&&!seen.insert((source.clone(),tid.clone(),r.get::<_,String>(3)?,format!("{:?}",r.get_ref(6)?),format!("{:?}",r.get_ref(7)?)));
            if exact || !names.insert((title.trim().to_lowercase(),artist.trim().to_lowercase())) {
                out.push(Duplicate{entry:r.get(0)?,label:format!("{title} · {artist} · {source} · {tid}"),exact});
            }
        }
        Ok(out)
    })
}
pub fn clean(db: &TwilightDb, view: &PlaylistSnapshot, selected: &HashSet<String>) -> DbResult<()> {
    let candidates = duplicates(db, view)?;
    if selected.is_empty()
        || !selected
            .iter()
            .all(|e| candidates.iter().any(|r| r.entry == *e))
    {
        return Err(DbError::invalid_arg("重复项已变化，请重新检查"));
    }
    db.write(|tx| {
        validate_snapshot(tx, view)?;
        editable(tx, &view.playlist.id)?;
        let before=crate::playlist_history::capture(tx,&view.playlist.id)?;
        remove_entries(
            tx,
            &view.playlist.id,
            selected.iter().map(String::as_str),
            now_epoch_ms(),
        )?;
        crate::playlist_history::record(tx,"清理重复",vec![before])
    })
}
