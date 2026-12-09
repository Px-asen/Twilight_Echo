//! Management actions on a captured provider selection. The snapshot retains its source;
//! app favorites and aggregate playlists do not masquerade as a provider account mutation.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, now_epoch_ms},
    music_search,
    playlist_lifecycle::normalize_playlist_name,
};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug)]
pub struct AggregateTarget {
    pub id: Option<String>,
    name: String,
}
impl AggregateTarget {
    pub fn capture(db: &TwilightDb, id: Option<&str>, name: &str) -> DbResult<Self> {
        let name = if id.is_none() {
            normalize_playlist_name(name)?
        } else {
            String::new()
        };
        db.read(|c|{
            let existing:Option<String>=if let Some(id)=id{
                Some(c.query_row("SELECT id FROM playlists WHERE id=?1 AND kind='aggregate' AND external_source_path IS NULL",[id],|r|r.get(0)).optional()?.ok_or_else(||DbError::NotFound("聚合歌单已变化，请重新选择".into()))?)
            }else{c.query_row("SELECT id FROM playlists WHERE name=?1 AND kind='aggregate' AND external_source_path IS NULL ORDER BY created_at LIMIT 1",[&name],|r|r.get(0)).optional()?};
            Ok(Self{id:existing,name})
        })
    }
    pub fn append(
        &self,
        db: &TwilightDb,
        rows: impl Iterator<Item = DbResult<Value>> + Send,
        cancel: &AtomicBool,
    ) -> DbResult<(String, usize)> {
        self.write(db,rows,None,cancel,|_,row|row)
    }
    /// Local library records include CUE selectors and source metadata outside the main row.
    /// Validate the source query and add its canonical snapshots in the target transaction.
    pub fn append_library(&self,db:&TwilightDb,tracks:&[crate::library::TrackRecord],revision:i64,cancel:&AtomicBool)->DbResult<(String,usize)> {
        self.append_library_query(db,tracks,&crate::library::QueryFence::library(revision),cancel)
    }
    pub fn append_library_query(&self,db:&TwilightDb,tracks:&[crate::library::TrackRecord],fence:&crate::library::QueryFence,cancel:&AtomicBool)->DbResult<(String,usize)>{
        self.write(db,tracks.iter(),Some(fence),cancel,|tx,track|music_search::track_data(tx,track))
    }
    fn write<T>(&self,db:&TwilightDb,rows:impl Iterator<Item=T>+Send,fence:Option<&crate::library::QueryFence>,cancel:&AtomicBool,hydrate:impl Fn(&rusqlite::Transaction<'_>,T)->DbResult<Value>+Send)->DbResult<(String,usize)>{
        db.write(move |tx|{
            let check=||if cancel.load(Ordering::Acquire){Err(DbError::invalid_arg("歌单操作已取消"))}else{Ok(())};check()?;
            if let Some(fence)=fence{fence.check(tx)?;}
            let now=now_epoch_ms();
            let id=if let Some(id)=&self.id{
                if !tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND kind='aggregate' AND external_source_path IS NULL)",[id],|r|r.get::<_,bool>(0))?{return Err(DbError::NotFound("聚合歌单已变化，请重新选择".into()))}id.clone()
            }else{
                if tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?1 AND kind='aggregate')",[&self.name],|r|r.get::<_,bool>(0))?{return Err(DbError::invalid_arg("读取期间已创建同名歌单，请重新选择"))}
                let id=format!("pl_{}",uuid::Uuid::new_v4());
                tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES(?1,?2,'aggregate','',0,1,?3,?3)",params![id,self.name,now])?;id
            };
            let mut known:HashSet<String>=tx.prepare("SELECT track_id FROM playlist_items WHERE playlist_id=?1")?.query_map([&id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<_>>()?;
            let mut pos=tx.query_row("SELECT COALESCE(MAX(position),-1)+1 FROM playlist_items WHERE playlist_id=?1",[&id],|r|r.get::<_,i64>(0))?;
            let mut added=0;let mut changed=self.id.is_none();
            let mut append=tx.prepare_cached("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?;
            for value in rows{check()?;let v=hydrate(tx,value)?;let tid=v["id"].as_str().filter(|v|!v.is_empty()).ok_or_else(||DbError::invalid_arg("歌单曲目标识无效"))?;
                let source=crate::playlist_migration::track_source(tid,&v);
                if source=="playlist-import"{return Err(DbError::invalid_arg("未匹配的导入条目不能作为可播放曲目添加"))}
                if known.insert(tid.into()){
                    let path=v["filePath"].as_str().unwrap_or("");let rev=crate::identity::reverse_playlist_path(path);append.execute(params![id,pos,uuid::Uuid::new_v4().to_string(),tid,source,path,rev,v.to_string(),now])?;pos+=1;added+=1;changed=true;
                }else{changed|=tx.execute("UPDATE playlist_items SET snapshot_json=?1 WHERE playlist_id=?2 AND track_id=?3 AND snapshot_json IS NULL",params![v.to_string(),id,tid])?>0;}
            }
            if changed{tx.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",params![id,now])?;bump_browse_revision_tx(tx,"playlists",now)?;}check()?;Ok((id,added))
        })
    }
}
pub fn set_favorites(
    db: &TwilightDb,
    rows: impl Iterator<Item = DbResult<Value>> + Send,
    state: bool,
    cancel: &AtomicBool,
) -> DbResult<()> {
    db.write(|tx| {
        let rev = crate::library::get_browse_revision_conn(tx, "library")?;
        let (versions, _) = music_search::read_versions(tx)?;
        music_search::set_favorites_tx(tx, rows, rev, &versions, state, cancel)
    })
}

/// Toggle the app favorites (never a provider account) for one captured selection.
pub fn toggle_app_favorites(db:&TwilightDb,rows:&[Value],cancel:&AtomicBool)->DbResult<(bool,usize)> {
    db.write(|tx|{
        let states=music_search::favorite_states_tx(tx,rows.iter().map(Ok))?;
        let enable=!states.iter().all(|liked|*liked);
        let changed=states.iter().filter(|liked|**liked!=enable).count();
        let rev=crate::library::get_browse_revision_conn(tx,"library")?;
        let (stamp,_)=music_search::read_versions(tx)?;
        music_search::set_favorites_tx(tx,rows.iter().map(Ok),rev,&stamp,enable,cancel)?;
        Ok((enable,changed))
    })
}
