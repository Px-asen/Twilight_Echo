//! A local removal selection is a set of physical files, not visible track IDs.
//! CUE siblings are fenced by SQLite row instance and version before an OS operation.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{TrackRecord, bump_browse_revision_tx, now_epoch_ms},
    music_preferences::exclusions::{LibraryExclusionRecord, remove_tracks_tx},
};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    id: String,
    instance: i64,
    version: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileSelection {
    pub path: String,
    pub title: String,
    pub artist: String,
    rows: Vec<Row>,
}
impl FileSelection {
    pub fn track_ids(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|r| r.id.as_str())
    }
}
fn rows(c: &Connection, path: &str) -> DbResult<Vec<Row>> {
    let mut q=c.prepare_cached("SELECT id,rowid_seq,version FROM tracks WHERE portable_path=?1 COLLATE NOCASE AND source='local' ORDER BY rowid_seq")?;
    Ok(q.query_map([path], |r| {
        Ok(Row {
            id: r.get(0)?,
            instance: r.get(1)?,
            version: r.get(2)?,
        })
    })?
    .collect::<Result<_, _>>()?)
}
pub fn capture(db: &TwilightDb, tracks: &[TrackRecord]) -> DbResult<Vec<FileSelection>> {
    let chosen = tracks
        .iter()
        .filter(|t| t.source == "local" && !t.portable_path.is_empty())
        .collect::<Vec<_>>();
    let mut files: Vec<FileSelection> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for t in &chosen {
        let path = &t.portable_path;
        if let std::collections::hash_map::Entry::Vacant(slot) =
            index.entry(path.to_ascii_lowercase())
        {
            if files.len() >= 10000 {
                return Err(DbError::Capacity("一次最多选择 10000 个本地文件".into()));
            }
            slot.insert(files.len());
            files.push(FileSelection {
                path: path.clone(),
                title: t.title.clone(),
                artist: t.artist.clone(),
                rows: Vec::new(),
            });
        }
    }
    if files.is_empty() {
        return Ok(files);
    }
    let paths = serde_json::to_string(&files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>())?;
    db.read(|c|{
        let mut query=c.prepare_cached("SELECT portable_path,id,rowid_seq,version FROM tracks WHERE source='local' AND portable_path COLLATE NOCASE IN (SELECT value FROM json_each(?1)) ORDER BY rowid_seq")?;
        let mut records=query.query([paths])?;
        while let Some(r)=records.next()?{
            let path:String=r.get(0)?;
            files[index[&path.to_ascii_lowercase()]].rows.push(Row{id:r.get(1)?,instance:r.get(2)?,version:r.get(3)?});
        }
        Ok(())
    })?;
    for t in chosen {
        let rows = &files[index[&t.portable_path.to_ascii_lowercase()]].rows;
        if rows
            .binary_search_by_key(&t.rowid_seq, |r| r.instance)
            .ok()
            .and_then(|i| rows.get(i))
            .is_none_or(|r| r.id != t.id || r.version != t.version)
        {
            return Err(DbError::invalid_arg("选中的歌曲已变化，请刷新后重试"));
        }
    }
    Ok(files)
}
fn fence(tx: &Transaction<'_>, f: &FileSelection) -> DbResult<()> {
    if f.rows.is_empty() || rows(tx, &f.path)? != f.rows {
        return Err(DbError::invalid_arg(format!(
            "文件中的曲目已变化，请重新选择：{}",
            f.path
        )));
    }
    Ok(())
}
fn remove_fenced(tx: &Transaction<'_>, f: &FileSelection, reason: &str) -> DbResult<usize> {
    let ids = f.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    let out = remove_tracks_tx(tx, &ids, true, reason, Some("local"))?;
    tx.execute(
        "UPDATE library_exclusions SET title=?2,artist=?3 WHERE path=?1 COLLATE NOCASE",
        params![f.path, f.title, f.artist],
    )?;
    Ok(out.removed_count)
}
pub fn exclude_batch(
    db: &TwilightDb,
    files: &[FileSelection],
) -> DbResult<Vec<Result<usize, String>>> {
    db.write(|tx| {
        let mut results = Vec::with_capacity(files.len());
        let mut accepted = Vec::new();
        let mut ids = Vec::new();
        for f in files {
            if !Path::new(&f.path).is_absolute() {
                results.push(Err("不是本地文件路径".into()));
                continue;
            }
            if let Err(e) = fence(tx, f) {
                results.push(Err(e.to_string()));
                continue;
            }
            results.push(Ok(f.rows.len()));
            accepted.push(f);
            ids.extend(f.rows.iter().map(|r| r.id.clone()));
        }
        if !ids.is_empty() {
            remove_tracks_tx(tx, &ids, true, "user", Some("local"))?;
            let mut update = tx.prepare_cached(
                "UPDATE library_exclusions SET title=?2,artist=?3 WHERE path=?1 COLLATE NOCASE",
            )?;
            for f in accepted {
                update.execute(params![f.path, f.title, f.artist])?;
            }
        }
        Ok(results)
    })
}
/// Commit the claim before invoking the OS. A crash never replays an OS file operation.
pub fn claim(db: &TwilightDb, f: &FileSelection) -> DbResult<()> {
    db.write(|tx| {
        fence(tx, f)?;
        tx.execute(
            "INSERT INTO local_recycle_claims(path,snapshot_json) VALUES(?1,?2)",
            params![f.path, serde_json::to_string(f)?],
        )?;
        Ok(())
    })
}
pub fn recycle_claimed(
    db: &TwilightDb,
    f: &FileSelection,
    recycle: impl FnOnce(&Path) -> Result<(), String> + Send,
) -> DbResult<Result<usize, String>> {
    db.write(|tx| {
        let claim: String = tx.query_row(
            "SELECT snapshot_json FROM local_recycle_claims WHERE path=?1",
            [&f.path],
            |r| r.get(0),
        )?;
        if claim != serde_json::to_string(f)? {
            return Err(DbError::invalid_arg("回收操作已变化"));
        }
        // Hold the writer lease through the OS acknowledgement. No database row can be replaced
        // between its version check and settlement, including by the filesystem watcher.
        let result = match fence(tx, f) {
            Err(e) => Err(e.to_string()),
            Ok(()) => match recycle(Path::new(&f.path)) {
                Ok(()) => Ok(remove_fenced(tx, f, "trash")?),
                Err(e) => Err(e),
            },
        };
        tx.execute("DELETE FROM local_recycle_claims WHERE path=?1", [&f.path])?;
        Ok(result)
    })
}
/// Reconcile only claims from the previous process, strictly by observed absence. If the file
/// still exists (or cannot be inspected), keep all tracks. Never send it to the OS again.
pub fn recover_claims(db: &TwilightDb) -> DbResult<usize> {
    db.write(|tx| {
        let json = tx
            .prepare("SELECT snapshot_json FROM local_recycle_claims")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut n = 0;
        for j in json {
            let f: FileSelection = serde_json::from_str(&j)?;
            match std::fs::symlink_metadata(&f.path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if fence(tx, &f).is_ok() {
                        n += remove_fenced(tx, &f, "trash")?;
                    }
                }
                Ok(_) => {}
                Err(_) => continue,
            }
            tx.execute("DELETE FROM local_recycle_claims WHERE path=?1", [&f.path])?;
        }
        Ok(n)
    })
}
/// Clear precisely the records shown in the dialog, or fail without mutating the collection.
pub fn clear_records(
    db: &TwilightDb,
    shown: &[LibraryExclusionRecord],
    paths: &[String],
) -> DbResult<usize> {
    db.write(|tx|{let wanted:HashSet<_>=paths.iter().map(|p|p.as_str()).collect();let mut n=0;
     for row in shown.iter().filter(|r|wanted.contains(r.path.as_str())){if tx.execute("DELETE FROM library_exclusions WHERE path=?1 COLLATE NOCASE AND created_at=?2 AND reason=?3 AND title=?4 AND artist=?5",params![row.path,row.created_at,row.reason,row.title,row.artist])?!=1{return Err(DbError::invalid_arg("移除记录已变化，请刷新后重试"))} n+=1;}
     if n!=wanted.len(){return Err(DbError::invalid_arg("所选移除记录已失效"))}
     if n>0{bump_browse_revision_tx(tx,"library",now_epoch_ms())?;}Ok(n)})
}
