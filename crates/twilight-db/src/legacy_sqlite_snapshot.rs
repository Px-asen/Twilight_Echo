//! A source connection opened READ_ONLY can still create WAL/SHM files next to the user's
//! database. SQLite is therefore opened only in a private directory. Compare the SQLite
//! generation on both sides of the copy; do not import a mixture of two WAL/checkpoint generations.
use crate::{DbError, DbResult};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};
fn side(path: &Path, suffix: &str) -> PathBuf {
    let mut n = path.as_os_str().to_owned();
    n.push(suffix);
    n.into()
}
#[derive(PartialEq, Eq)]
struct Fence {
    len: u64,
    mtime: SystemTime,
    head: Vec<u8>,
    tail: Vec<u8>,
}
fn fence(path: &Path, header: usize, tail: bool) -> std::io::Result<Option<Fence>> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = f.metadata()?;
    let mut head = vec![0; header.min(meta.len() as usize)];
    f.read_exact(&mut head)?;
    let mut end = vec![];
    if tail && meta.len() >= 32 {
        // The salt and checksum in the last WAL frame header change on a rewrite.
        let page = u32::from_be_bytes(head[8..12].try_into().unwrap()) as u64;
        if (512..=65536).contains(&page) && page.is_power_of_two() {
            let frames = (meta.len() - 32) / (page + 24);
            if frames > 0 {
                f.seek(SeekFrom::Start(32 + (frames - 1) * (page + 24)))?;
                end.resize(24, 0);
                f.read_exact(&mut end)?;
            }
        }
    }
    Ok(Some(Fence {
        len: meta.len(),
        mtime: meta.modified()?,
        head,
        tail: end,
    }))
}
fn generation(path: &Path) -> std::io::Result<[Option<Fence>; 4]> {
    // WAL-index bytes 120..128 contain reader locks, not changes to the committed state.
    Ok([
        fence(path, 100, false)?,
        fence(&side(path, "-wal"), 32, true)?,
        fence(&side(path, "-shm"), 100, false)?,
        fence(&side(path, "-journal"), 32, false)?,
    ])
}
pub(crate) struct Snapshot {
    _directory: tempfile::TempDir,
    path: PathBuf,
}
impl Snapshot {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn open(source: &Path) -> DbResult<Option<Self>> {
        if !source.is_file() {
            return Ok(None);
        }
        for _ in 0..3 {
            let before = match generation(source) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => continue,
                Err(e) => return Err(e.into()),
            };
            if before[3].as_ref().is_some_and(|j| j.len > 0) {
                return Err(DbError::Sync(
                    "原版正在写入或恢复回滚日志，请关闭原版后重试".into(),
                ));
            }
            let dir = tempfile::Builder::new()
                .prefix("twilight-legacy-sqlite-")
                .tempdir()?;
            let dest = dir.path().join("legacy.sqlite");
            fs::copy(source, &dest)?;
            if before[1].as_ref().is_some_and(|w| w.len > 0) {
                match fs::copy(side(source, "-wal"), side(&dest, "-wal")) {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            let after = match generation(source) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => continue,
                Err(e) => return Err(e.into()),
            };
            if after == before {
                return Ok(Some(Self {
                    _directory: dir,
                    path: dest,
                }));
            }
        }
        Err(DbError::Sync(
            "原版数据库在复制期间持续变化，请稍后重试".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_source_stays_closed_and_committed_wal_rows_survive() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("db.sqlite");
        let db = rusqlite::Connection::open(&p).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;PRAGMA wal_autocheckpoint=0;CREATE TABLE audio(i INTEGER);PRAGMA wal_checkpoint(TRUNCATE);INSERT INTO audio VALUES(42);").unwrap();
        let live = Snapshot::open(&p).unwrap().unwrap();
        db.execute_batch("INSERT INTO audio VALUES(8)").unwrap();
        let read = rusqlite::Connection::open(live.path()).unwrap();
        assert_eq!(
            read.query_row("SELECT SUM(i) FROM audio", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            42
        );
        drop(read);
        drop(db);
        assert!(!side(&p, "-wal").exists() && !side(&p, "-shm").exists());
        let closed = Snapshot::open(&p).unwrap().unwrap();
        let read = rusqlite::Connection::open(closed.path()).unwrap();
        assert_eq!(
            read.query_row("SELECT SUM(i) FROM audio", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            50
        );
        assert!(!side(&p, "-wal").exists() && !side(&p, "-shm").exists());
    }
}
