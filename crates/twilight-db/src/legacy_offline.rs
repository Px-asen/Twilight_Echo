//! Finish an imported, frozen Electron catalog with its original first-party indexer.
//! The durable private copy is also the retry input; generated identities never change on retry.
use crate::{DbError, DbResult, TwilightDb};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, rc::Rc};

const DOMAIN: &str = "legacy_offline_catalog";
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OfflineCatalogReport {
    pub snapshot: PathBuf,
    pub source_root: PathBuf,
    pub origin: String,
    pub cancelled_imports: usize,
    pub recordings: usize,
    pub complete: bool,
}

pub fn status(db: &TwilightDb) -> DbResult<Option<OfflineCatalogReport>> {
    db.read(|c| {
        let raw: Option<String> = c.query_row("SELECT watermark_text FROM legacy_sync_watermarks WHERE domain=?", [DOMAIN], |r| r.get(0)).optional()?;
        raw.map(|s| {
            let mut report: OfflineCatalogReport = serde_json::from_str(&s)?;
            // A moved/restored profile owns its own durable copy, even if the old
            // profile still exists. Source identity stays unchanged for history.
            if let Some(profile) = db.path().and_then(Path::parent)
                && let Some(directory) = report.snapshot.parent()
                && directory.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new("legacy-migration"))
                && let Some(id) = directory.file_name().and_then(|s| s.to_str())
                && uuid::Uuid::parse_str(id).is_ok()
                && report.snapshot.file_name() == Some(std::ffi::OsStr::new("music-library.sqlite"))
            {
                report.snapshot = profile.join("legacy-migration").join(id).join("music-library.sqlite");
            }
            Ok(report)
        }).transpose()
    })
}
fn save(db: &TwilightDb, report: &OfflineCatalogReport) -> DbResult<()> {
    db.write(|tx| save_tx(tx, report))
}
pub(crate) fn save_tx(tx: &rusqlite::Transaction<'_>, report: &OfflineCatalogReport) -> DbResult<()> {
    let raw = serde_json::to_string(report)?;
    tx.execute("INSERT INTO legacy_sync_watermarks(domain,watermark_revision,watermark_ms,watermark_text,source_mtime_ms,source_size,synced_at) VALUES(?1,1,0,?2,0,0,?3) ON CONFLICT(domain) DO UPDATE SET watermark_text=excluded.watermark_text,synced_at=excluded.synced_at", params![DOMAIN,raw,crate::library::now_epoch_ms()])?;
    Ok(())
}

/// Explicitly completes the attached import and ends automatic reads from its frozen source.
/// Previously committed playlists remain; unpublished platform batches are cancelled, never committed.
pub fn complete(db: &TwilightDb, root: &Path) -> DbResult<OfflineCatalogReport> {
    let mut report = if let Some(saved) = status(db)? { saved } else {
        let path = db.path().and_then(Path::parent).ok_or_else(|| DbError::invalid_arg("离线迁移需要持久化资料目录"))?;
        let source = root.join("music-library.sqlite");
        let view = crate::legacy_sqlite_snapshot::Snapshot::open(&source)?.ok_or_else(|| DbError::Sync("未找到旧版曲库快照".into()))?;
        let original = std::fs::canonicalize(root)?;
        let origin = original.to_string_lossy().replace('\\', "/").to_lowercase();
        let imported = db.read(|c| Ok(c.query_row("SELECT count(*)=1 AND min(source_root)=?1 FROM metadata_history_imports", [&origin], |r| r.get::<_, bool>(0))?))?;
        if !imported { return Err(DbError::Sync("请先读取这份旧版曲库；离线完成仅适用于单一已导入来源".into())); }
        let directory = path.join("legacy-migration").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&directory)?;
        let snapshot = directory.join("music-library.sqlite");
        let input = Connection::open(view.path())?;
        let versions = { let mut s = input.prepare("SELECT id,version FROM tracks ORDER BY id")?; s.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?.collect::<Result<Vec<_>,_>>()? };
        let matches = db.read(|c| {
            let mut s = c.prepare("SELECT t.id,CAST(json_extract(e.source_payload_json,'$.__legacyVersion') AS INTEGER) FROM tracks t JOIN track_ext e ON e.track_id=t.id WHERE json_extract(e.source_payload_json,'$.__legacySynced')=1 ORDER BY t.id")?;
            Ok(s.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?.collect::<Result<Vec<_>,_>>()? == versions)
        })?;
        if !matches { return Err(DbError::Sync("旧版曲目已变化，请先重新读取旧版曲库，再离线完成迁移".into())); }
        let mut output = Connection::open(&snapshot)?;
        rusqlite::backup::Backup::new(&input, &mut output)?.run_to_completion(256, std::time::Duration::ZERO, None)?;
        drop(output);
        let (cancelled_imports, recordings) = finish_copy(&snapshot)?;
        let saved = OfflineCatalogReport {snapshot, source_root: original, origin, cancelled_imports, recordings, complete: false};
        saved
    };
    if report.complete { return Ok(report); }
    crate::legacy_sync::apply_completed_catalog(db, &report)?;
    report.complete = true;
    save(db, &report)?;
    Ok(report)
}

fn finish_copy(path: &Path) -> DbResult<(usize, usize)> {
    let db = Rc::new(Connection::open(path)?);
    db.execute_batch("PRAGMA foreign_keys=ON; BEGIN IMMEDIATE")?;
    let result = (|| {
        let vm = Runtime::new().map_err(DbError::invalid_arg)?;
        vm.set_memory_limit(64 * 1024 * 1024);
        vm.set_max_stack_size(512 * 1024);
        let context = Context::full(&vm).map_err(DbError::invalid_arg)?;
        let weak = Rc::downgrade(&db);
        context.with(|cx| -> DbResult<(usize, usize)> {
            let globals = cx.globals();
            globals.set("__legacyUuid", Function::new(cx.clone(), || uuid::Uuid::new_v4().to_string()).map_err(DbError::invalid_arg)?).map_err(DbError::invalid_arg)?;
            globals.set("__legacySql", Function::new(cx.clone(), move |mode: String, sql: String, args: String| {
                let result = weak.upgrade().ok_or(DbError::ChannelClosed).and_then(|c| crate::metadata_work::sql(&c,&mode,&sql,&args));
                result.unwrap_or_else(|e| serde_json::json!({"error":e.to_string()})).to_string()
            }).map_err(DbError::invalid_arg)?).map_err(DbError::invalid_arg)?;
            cx.eval::<(),_>(include_str!("../assets/legacy-catalog.js")).catch(&cx).map_err(DbError::invalid_arg)?;
            let abort: Function = globals.get("__legacyAbortImports").map_err(DbError::invalid_arg)?;
            let cancelled: usize = abort.call(()).catch(&cx).map_err(DbError::invalid_arg)?;
            let advance: Function = globals.get("__legacyComplete").map_err(DbError::invalid_arg)?;
            let mut previous = None;
            loop {
                let raw: String = advance.call(()).catch(&cx).map_err(DbError::invalid_arg)?;
                let value: serde_json::Value = serde_json::from_str(&raw)?;
                if let Some(error) = value["error"].as_str() { return Err(DbError::Sync(error.into())); }
                if value["result"]["localPending"] == false { break; }
                let position: String = db.query_row("SELECT json_group_object(key,value) FROM (SELECT key,value FROM catalog_state ORDER BY key)", [], |r| r.get(0))?;
                if previous.as_ref() == Some(&position) { return Err(DbError::Sync("旧库目录索引未继续推进".into())); }
                previous = Some(position);
            }
            let recordings = db.query_row("SELECT count(*) FROM catalog_entities WHERE kind='recording'", [], |r| r.get(0))?;
            Ok((cancelled, recordings))
        })
    })();
    match result {
        Ok(value) => { db.execute_batch("COMMIT")?; Ok(value) }
        Err(error) => { let _ = db.execute_batch("ROLLBACK"); Err(error) }
    }
}
