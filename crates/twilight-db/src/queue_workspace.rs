//! Source-shaped queue workspace documents with transactional revision and queue ownership.
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const MAX_SESSIONS: usize = 20;
pub const MAX_HISTORY: usize = 200;
const DOMAIN: &str = "queue_workspace";
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueReference {
    pub id: String,
    pub revision: i64,
    pub entry_id: String,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub play_mode: String,
    pub entries: Vec<Value>,
    pub original_entry_ids: Vec<String>,
    pub current_entry_id: Option<String>,
    pub position: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_queue: Option<QueueReference>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub played_at: String,
    pub track: Value,
    pub play_mode: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub version: u8,
    pub sessions: Vec<Session>,
    pub history: Vec<HistoryEntry>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            version: 1,
            sessions: Vec::new(),
            history: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub version: u8,
    pub revision: i64,
    pub saved_at: String,
    pub data: Document,
}

fn text(value: &str, max: usize) -> bool {
    value.encode_utf16().count() <= max && !value.contains('\0')
}
fn identity(value: &str) -> bool {
    text(value, 8192) && !value.trim().is_empty()
}
fn timestamp(conn: &Connection, value: &str) -> DbResult<bool> {
    Ok(text(value, 40)
        && conn.query_row("SELECT julianday(?1) IS NOT NULL", [value], |r| r.get(0))?)
}
pub fn iso_timestamp(conn: &Connection, now: i64) -> DbResult<String> {
    Ok(conn.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?1/1000.0,'unixepoch')",
        [now],
        |r| r.get(0),
    )?)
}
fn valid_mode(mode: &str, heart: bool) -> bool {
    matches!(mode, "sequential" | "listLoop" | "repeat" | "shuffle") || heart && mode == "heart"
}

pub fn validate_track(track: &Value) -> DbResult<()> {
    let invalid = || DbError::invalid_arg("会话歌曲身份或字段无效");
    if !track.is_object()
        || !["id", "queueEntryId", "source"]
            .iter()
            .all(|key| track[*key].as_str().is_some_and(identity))
        || !["title", "artist", "album"]
            .iter()
            .all(|key| track[*key].as_str().is_some_and(|s| text(s, 8192)))
        || !track["duration"]
            .as_f64()
            .is_some_and(|n| n.is_finite() && n >= 0.)
        || track.get("streamUrl").is_some()
        || track.get("cover").is_some()
        || track
            .get("sourceSelection")
            .is_some_and(|s| s != "explicit")
    {
        return Err(invalid());
    }
    if let Some(path) = track.get("filePath") {
        let path = path.as_str().filter(|s| identity(s)).ok_or_else(invalid)?;
        if track["source"] != "local"
            || (path.find(':').is_some_and(|i| {
                i != 1
                    || !path.as_bytes()[0].is_ascii_alphabetic()
                    || !matches!(path.as_bytes().get(2), Some(b'/' | b'\\'))
            }))
        {
            return Err(invalid());
        }
    }
    if track
        .get("subTrack")
        .is_some_and(|s| track["source"] != "local" || !s.as_str().is_some_and(|s| text(s, 8192)))
    {
        return Err(invalid());
    }
    if track.get("ncmSongId").is_some_and(|v| {
        !v.as_u64()
            .is_some_and(|n| n > 0 && n <= 9_007_199_254_740_991)
    }) {
        return Err(invalid());
    }
    if let Some(cue) = track.get("cueRange") {
        let start = cue["startSeconds"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.)
            .ok_or_else(invalid)?;
        if !cue["endSeconds"]
            .as_f64()
            .is_some_and(|v| v.is_finite() && v > start && v <= 9_007_199_254_740_991.)
        {
            return Err(invalid());
        }
        for key in [
            "pregapSeconds",
            "virtualPregapSeconds",
            "sourcePregapSeconds",
        ] {
            if cue.get(key).is_some_and(|v| {
                !v.as_f64().is_some_and(|v| {
                    v.is_finite() && v >= 0. && (key != "sourcePregapSeconds" || v <= start)
                })
            }) {
                return Err(invalid());
            }
        }
    }
    if let Some(network) = track.get("network") {
        if track["source"] != "network"
            || !["profileId", "entryId", "path"]
                .iter()
                .all(|key| network[*key].as_str().is_some_and(identity))
            || !network["name"].as_str().is_some_and(|s| text(s, 8192))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn validate(conn: &Connection, document: &Document) -> DbResult<()> {
    let invalid = || DbError::invalid_arg("会话文档无效或超过容量限制");
    if document.version != 1
        || document.sessions.len() > MAX_SESSIONS
        || document.history.len() > MAX_HISTORY
        || document
            .sessions
            .iter()
            .map(|s| s.entries.len())
            .sum::<usize>()
            > 40_000
    {
        return Err(invalid());
    }
    let mut ids = HashSet::new();
    for session in &document.sessions {
        if !identity(&session.id)
            || !ids.insert(&session.id)
            || !text(&session.name, 120)
            || session.name.trim().is_empty()
            || !timestamp(conn, &session.created_at)?
            || !timestamp(conn, &session.updated_at)?
            || !valid_mode(&session.play_mode, false)
            || !session.position.is_finite()
            || session.position < 0.
            || session.entries.len() > 20_000
        {
            return Err(invalid());
        }
        if let Some(reference) = &session.library_queue {
            if !identity(&reference.id)
                || reference.id.encode_utf16().count() > 128
                || !identity(&reference.entry_id)
                || reference.revision < 0
                || reference.revision > 9_007_199_254_740_991
                || reference.index as u64 > 9_007_199_254_740_991
                || !session.entries.is_empty()
                || !session.original_entry_ids.is_empty()
                || session.current_entry_id.as_ref() != Some(&reference.entry_id)
            {
                return Err(invalid());
            }
        } else {
            if session.entries.is_empty() {
                return Err(invalid());
            }
            let mut entries = HashSet::new();
            for entry in &session.entries {
                validate_track(entry)?;
                if !entries.insert(entry["queueEntryId"].as_str().unwrap()) {
                    return Err(invalid());
                }
            }
            if session
                .current_entry_id
                .as_ref()
                .is_some_and(|id| !entries.contains(id.as_str()))
                || session.original_entry_ids.len() != entries.len()
                || session
                    .original_entry_ids
                    .iter()
                    .collect::<HashSet<_>>()
                    .len()
                    != entries.len()
                || !session
                    .original_entry_ids
                    .iter()
                    .all(|id| entries.contains(id.as_str()))
            {
                return Err(invalid());
            }
        }
    }
    for entry in &document.history {
        if !identity(&entry.id)
            || !timestamp(conn, &entry.played_at)?
            || !valid_mode(&entry.play_mode, true)
        {
            return Err(invalid());
        }
        validate_track(&entry.track)?;
    }
    Ok(())
}

pub(crate) fn read_conn(conn: &Connection) -> DbResult<Snapshot> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT revision,payload_json FROM app_kv_domains WHERE domain=?1",
            [DOMAIN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((revision, raw)) = row {
        let snapshot: Snapshot = serde_json::from_str(&raw)?;
        if snapshot.version != 2 || snapshot.revision != revision || revision < 0 {
            return Err(DbError::Sync("会话修订号损坏".into()));
        }
        validate(conn, &snapshot.data)?;
        Ok(snapshot)
    } else {
        Ok(Snapshot {
            version: 2,
            revision: 0,
            saved_at: String::new(),
            data: Document::default(),
        })
    }
}
pub fn read(db: &TwilightDb) -> DbResult<Snapshot> {
    db.read(read_conn)
}

pub(crate) fn write_tx(tx: &Transaction<'_>, snapshot: &Snapshot, now: i64) -> DbResult<()> {
    validate(tx, &snapshot.data)?;
    let raw = serde_json::to_string(snapshot)?;
    if raw.len() > MAX_BYTES {
        return Err(DbError::Capacity("会话文档超过 32 MiB".into()));
    }
    tx.execute("DELETE FROM queue_references WHERE owner='workspace'", [])?;
    for session in &snapshot.data.sessions {
        if let Some(reference) = &session.library_queue {
            // Missing imported queues remain visible; their restore reports the missing resource.
            tx.execute("INSERT OR IGNORE INTO queue_references(owner,queue_id,updated_at) SELECT 'workspace',id,?2 FROM queues WHERE id=?1",params![reference.id,now])?;
        }
    }
    tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(domain) DO UPDATE SET revision=excluded.revision,payload_json=excluded.payload_json,updated_at=excluded.updated_at",params![DOMAIN,snapshot.revision,raw,now])?;
    Ok(())
}

#[derive(Debug, Clone)]
pub enum Edit {
    Save {
        id: Option<String>,
        name: String,
        reference: QueueReference,
        position: f64,
        play_mode: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Remove {
        id: String,
    },
}
fn normalize_name(name: &str, sessions: &[Session], id: &str) -> DbResult<String> {
    let name = name.trim();
    if name.is_empty() || !text(name, 120) {
        return Err(DbError::invalid_arg("会话名称须为 1–120 个字符"));
    }
    if sessions
        .iter()
        .any(|s| s.id != id && s.name.to_lowercase() == name.to_lowercase())
    {
        return Err(DbError::invalid_arg(
            "已有同名会话，请使用覆盖操作或更换名称",
        ));
    }
    Ok(name.into())
}
pub fn edit(db: &TwilightDb, expected: i64, command: Edit, now: i64) -> DbResult<Snapshot> {
    db.write(|tx| {
        let mut current = read_conn(tx)?;
        if current.revision != expected {
            return Err(DbError::StaleRevision {
                expected,
                actual: current.revision,
            });
        }
        let stamp = iso_timestamp(tx, now)?;
        match command {
            Edit::Save {
                id,
                name,
                reference,
                position,
                play_mode,
            } => {
                let existing = id
                    .as_ref()
                    .and_then(|id| current.data.sessions.iter().position(|s| s.id == *id));
                if id.is_some() && existing.is_none() {
                    return Err(DbError::NotFound("此会话已删除，请保存为新会话".into()));
                }
                let id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let name = normalize_name(&name, &current.data.sessions, &id)?;
                let queue = crate::queue::get_queue_snapshot_conn(tx, &reference.id)?;
                if queue.revision != reference.revision
                    || queue.index != reference.index as i64
                    || queue.selected_entry_id.as_ref() != Some(&reference.entry_id)
                {
                    return Err(DbError::Sync("播放队列已变化，请重新保存".into()));
                }
                let session = Session {
                    id,
                    name,
                    created_at: existing
                        .map(|i| current.data.sessions[i].created_at.clone())
                        .unwrap_or_else(|| stamp.clone()),
                    updated_at: stamp.clone(),
                    play_mode: if play_mode == "heart" {
                        "sequential".into()
                    } else {
                        play_mode
                    },
                    entries: Vec::new(),
                    original_entry_ids: Vec::new(),
                    current_entry_id: Some(reference.entry_id.clone()),
                    position,
                    library_queue: Some(reference),
                    extra: BTreeMap::new(),
                };
                if let Some(i) = existing {
                    current.data.sessions[i] = session;
                } else {
                    current.data.sessions.push(session);
                }
            }
            Edit::Rename { id, name } => {
                let name = normalize_name(&name, &current.data.sessions, &id)?;
                let session = current
                    .data
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or_else(|| DbError::NotFound("此会话已删除".into()))?;
                session.name = name;
                session.updated_at = stamp.clone();
            }
            Edit::Remove { id } => current.data.sessions.retain(|s| s.id != id),
        }
        current.revision += 1;
        current.saved_at = stamp;
        write_tx(tx, &current, now)?;
        Ok(current)
    })
}

pub fn append_history(db: &TwilightDb, entry: HistoryEntry, now: i64) -> DbResult<Snapshot> {
    db.write(|tx| {
        let mut current = read_conn(tx)?;
        if current.data.history.iter().any(|e| e.id == entry.id) {
            return Ok(current);
        }
        if let Some(id)=entry.track["id"].as_str() {
            let changed=tx.execute("INSERT INTO album_native_last_played(track_id,played_at)
                SELECT id,CAST(round((julianday(?2)-2440587.5)*86400000) AS INTEGER) FROM tracks
                WHERE id=?1 AND source=?3 AND julianday(?2) IS NOT NULL
                ON CONFLICT(track_id) DO UPDATE SET played_at=excluded.played_at WHERE excluded.played_at>album_native_last_played.played_at",params![id,entry.played_at,entry.track["source"].as_str().unwrap_or("local")])?;
            if changed>0 {tx.execute("UPDATE browse_revisions SET revision=revision+1,updated_at=?1 WHERE scope='albumHistory'",[now])?;}
        }
        current.data.history.push(entry);
        let excess = current.data.history.len().saturating_sub(MAX_HISTORY);
        current.data.history.drain(..excess);
        current.revision += 1;
        current.saved_at = iso_timestamp(tx, now)?;
        write_tx(tx, &current, now)?;
        Ok(current)
    })
}

/// Import keeps independent source and applied revisions; repeats never overwrite local edits.
pub fn import_document(db: &TwilightDb, origin: &str, raw: &str, now: i64) -> DbResult<bool> {
    import_document_with_receipt(db, origin, raw, raw, now)
}

pub fn import_receipt_unchanged(db: &TwilightDb, origin: &str, receipt: &str) -> DbResult<bool> {
    db.read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM queue_workspace_imports WHERE origin=?1 AND document_json=?2)",params![origin,receipt],|r|r.get(0))?))
}

/// Converted older native documents keep their original bytes as the import baseline.
pub fn import_document_with_receipt(
    db: &TwilightDb,
    origin: &str,
    raw: &str,
    receipt: &str,
    now: i64,
) -> DbResult<bool> {
    if raw.len() > MAX_BYTES {
        return Err(DbError::Capacity("原版会话超过 32 MiB".into()));
    }
    let value: Value = serde_json::from_str(raw)?;
    let source: Snapshot = if value["version"] == 2 {
        serde_json::from_value(value)?
    } else {
        Snapshot {
            version: 2,
            revision: 0,
            saved_at: db.read(|c| iso_timestamp(c, now))?,
            data: serde_json::from_value(value)?,
        }
    };
    db.write(|tx|{
        validate(tx,&source.data)?;
        if source.revision<0||source.version!=2{return Err(DbError::invalid_arg("原版会话版本无效"));}
        let baseline:Option<(String,i64)>=tx.query_row("SELECT document_json,applied_revision FROM queue_workspace_imports WHERE origin=?1",[origin],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if baseline.as_ref().is_some_and(|(before,_)|before==receipt){return Ok(false);}
        let local=read_conn(tx)?;
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM app_kv_domains WHERE domain=?1)",[DOMAIN],|r|r.get(0))?;
        if baseline.as_ref().is_some_and(|(_,rev)|*rev!=local.revision)||baseline.is_none()&&exists&&local.data!=source.data {
            return Err(DbError::Sync("原版与 GPUI 会话均有修改，保留本地会话；请处理导入冲突".into()));
        }
        let imported=Snapshot{revision:if exists{local.revision+1}else{source.revision},..source};
        write_tx(tx,&imported,now)?;
        tx.execute("INSERT INTO queue_workspace_imports VALUES(?1,?2,?3) ON CONFLICT(origin) DO UPDATE SET document_json=excluded.document_json,applied_revision=excluded.applied_revision",params![origin,receipt,imported.revision])?;
        Ok(true)
    })
}

pub fn import_legacy_directory(db: &TwilightDb, root: &std::path::Path) -> DbResult<bool> {
    let file = root.join("queue-workspace.json");
    if !file.is_file() {
        return Ok(false);
    }
    let meta = std::fs::metadata(&file)?;
    if meta.len() > MAX_BYTES as u64 {
        return Err(DbError::Capacity("原版会话超过 32 MiB".into()));
    }
    let raw = std::fs::read_to_string(&file)?;
    let origin = format!(
        "electron:{}",
        std::fs::canonicalize(root)?
            .to_string_lossy()
            .replace('\\', "/")
            .to_lowercase()
    );
    import_document(db, &origin, &raw, crate::library::now_epoch_ms())
}

pub struct RestoredEntry {
    pub entry_id: String,
    pub track_id: String,
    pub original_position: usize,
    pub snapshot: Value,
}

/// Publish a resolved array session without changing occurrence IDs or pre-shuffle order.
pub fn publish_restored_queue(
    db: &TwilightDb,
    session: &Session,
    sessions: &[Session],
    entries: &[RestoredEntry],
    selected: usize,
    local_tracks: &[crate::library::TrackRecord],
    cancelled: impl Fn() -> bool + Sync,
) -> DbResult<String> {
    db.write(|tx|{
        if cancelled(){return Err(DbError::Sync("已取消恢复会话".into()));}
        if read_conn(tx)?.data.sessions != sessions {return Err(DbError::Sync("会话已变化，请重新选择".into()));}
        crate::library::validate_track_fences(tx,local_tracks)?;
        insert_restored(tx,&session.play_mode,"session",entries,selected,&cancelled)
    })
}

/// Original active-session arrays have no durable queue ID. Keep their occurrence IDs,
/// displayed order and original order without shuffling or replaying any on-disk URL.
pub fn publish_electron_active(db:&TwilightDb,mode:&str,entries:&[RestoredEntry],selected:usize)->DbResult<String>{
    db.write(|tx|insert_restored(tx,mode,"electron-active",entries,selected,&||false))
}
fn insert_restored(tx:&Transaction<'_>,play_mode:&str,origin:&str,entries:&[RestoredEntry],selected:usize,cancelled:&dyn Fn()->bool)->DbResult<String>{
        if entries.is_empty()||selected>=entries.len(){return Err(DbError::invalid_arg("会话中没有可用资源"));}
        let id=uuid::Uuid::new_v4().to_string();
        let now=crate::library::now_epoch_ms();
        let mode=match play_mode{"listLoop"=>"loop","repeat"=>"repeat_one",other=>other};
        tx.execute("INSERT INTO queues(id,state,ordering,play_mode,selected_entry,total_count,revision,source_kind,created_at,updated_at) VALUES(?1,'ready',?2,?3,?4,?5,1,?7,?6,?6)",params![id,if mode=="shuffle"{"shuffle"}else{"original"},mode,entries[selected].entry_id,entries.len(),now,origin])?;
        for (i,entry) in entries.iter().enumerate(){
            if i%200==0&&cancelled(){return Err(DbError::Sync("已取消恢复会话".into()));}
            tx.execute("INSERT INTO queue_entries VALUES(?1,?2,?3,?4,?5)",params![id,i,entry.original_position,entry.entry_id,entry.track_id])?;
            tx.execute("INSERT INTO queue_snapshots VALUES(?1,?2,?3)",params![id,entry.entry_id,entry.snapshot.to_string()])?;
        }
        if cancelled(){return Err(DbError::Sync("已取消恢复会话".into()));}
        Ok(id)
}
