//! Transactional snapshots for local playlist edits. No remote mutations on restore.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, now_epoch_ms},
    playlist_migration::{capture_contents, local_revision, restore_contents},
};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};

const RETENTION: i64 = 30 * 86_400_000;

#[derive(Serialize, Deserialize)]
pub(crate) struct Snapshot {
    id: String,
    header: Option<String>,
    items: String,
    sources: String,
    expected: Option<i64>,
}

pub(crate) fn capture(tx: &Transaction<'_>, id: &str) -> DbResult<Snapshot> {
    let (header, items) = capture_contents(tx, id)?;
    let sources=tx.query_row("SELECT json_group_array(json_array(track_id,position,retained_json)) FROM version_playlist_sources WHERE playlist_id=?1",[id],|r|r.get(0))?;
    Ok(Snapshot {
        id: id.to_owned(),
        header,
        items,
        sources,
        expected: None,
    })
}

pub(crate) fn record(
    tx: &Transaction<'_>,
    action: &str,
    mut before: Vec<Snapshot>,
) -> DbResult<()> {
    let now = now_epoch_ms();
    let mut names = vec![];
    let mut deleted = false;
    for s in &mut before {
        s.expected = local_revision(tx, &s.id)?;
        deleted |= s.expected.is_none();
        let name: String = tx.query_row(
            "SELECT coalesce(json_extract(?1,'$.name'),(SELECT name FROM playlists WHERE id=?2))",
            params![s.header, s.id],
            |r| r.get(0),
        )?;
        names.push(name);
    }
    let label = format!("{action} · {}", names.join(" → "));
    tx.execute(
        "INSERT INTO playlist_history(created_at,label,deleted,snapshots) VALUES(?1,?2,?3,?4)",
        params![now, label, deleted, serde_json::to_string(&before)?],
    )?;
    tx.execute("DELETE FROM playlist_history WHERE created_at < ?1 OR id IN (SELECT id FROM playlist_history WHERE deleted=0 ORDER BY id DESC LIMIT -1 OFFSET 20)",[now-RETENTION])?;
    Ok(())
}

#[derive(Clone)]
pub struct Entry {
    pub id: i64,
    pub label: String,
    pub deleted: bool,
    pub time: i64,
}

pub fn list(db: &TwilightDb) -> DbResult<Vec<Entry>> {
    db.read(|c|{
        let mut q=c.prepare("SELECT id,label,deleted,created_at FROM playlist_history WHERE created_at>=?1 ORDER BY deleted,id DESC")?;
        Ok(q.query_map([now_epoch_ms()-RETENTION],|r|Ok(Entry{id:r.get(0)?,label:r.get(1)?,deleted:r.get(2)?,time:r.get(3)?}))?.collect::<Result<_,_>>()?)
    })
}

pub fn restore(db: &TwilightDb, key: i64) -> DbResult<()> {
    db.write(|tx|{
        let now=now_epoch_ms();
        let raw:String=tx.query_row("SELECT snapshots FROM playlist_history WHERE id=?1 AND created_at>=?2",params![key,now-RETENTION],|r|r.get(0))?;
        for s in serde_json::from_str::<Vec<Snapshot>>(&raw)?{
            if local_revision(tx,&s.id)?!=s.expected{
                return Err(DbError::Sync("歌单已有其他修改，未覆盖现有内容".into()))
            }
            if s.expected.is_none() && tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=json_extract(?1,'$.name'))",[&s.header],|r|r.get::<_,bool>(0))? {
                return Err(DbError::invalid_arg("已有同名歌单，请先重命名"))
            }
            // Shelf reordering is independent of song edits and does not advance the playlist revision.
            let order:Option<i64>=tx.query_row("SELECT (SELECT json_extract(metadata_json,'$.shelfOrder') FROM playlists WHERE id=?1)",[&s.id],|r|r.get(0))?;
            restore_contents(tx,&s.id,s.header,&s.items,s.expected)?;
            if let Some(order)=order{
                tx.execute("UPDATE playlists SET metadata_json=json_set(metadata_json,'$.shelfOrder',?2) WHERE id=?1",params![s.id,order])?;
            }
            tx.execute("DELETE FROM version_playlist_sources WHERE playlist_id=?1",[&s.id])?;
            tx.execute("INSERT INTO version_playlist_sources(playlist_id,track_id,position,retained_json) SELECT ?1,value->>0,value->>1,value->>2 FROM json_each(?2)",params![s.id,s.sources])?;
        }
        tx.execute("DELETE FROM playlist_history WHERE id=?1",[key])?;
        bump_browse_revision_tx(tx,"playlists",now)?;
        Ok(())
    })
}
