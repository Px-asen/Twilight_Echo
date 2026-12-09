//! Queue snapshots and structural undo receipts imported as one revision-fenced transaction.
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    position: i64,
    original_position: i64,
    entry_id: String,
    track_id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HistoryEntry {
    entry: Entry,
    snapshot: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct History {
    id: i64,
    revision: i64,
    kind: String,
    payload: String,
    entries: Vec<HistoryEntry>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct QueueDocument {
    id: String,
    revision: i64,
    created_at: i64,
    selected: Option<String>,
    ordering: String,
    total: i64,
    mode: Option<String>,
    entries: Vec<Entry>,
    snapshots: BTreeMap<String, String>,
    history: Vec<History>,
}

fn table(conn: &Connection, name: &str) -> DbResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |r| r.get(0),
    )?)
}
fn mode(value: Option<&str>) -> DbResult<Option<&'static str>> {
    Ok(match value {
        None => None,
        Some("sequential") => Some("sequential"),
        Some("listLoop" | "loop") => Some("loop"),
        Some("repeat" | "repeat_one") => Some("repeat_one"),
        Some("shuffle") => Some("shuffle"),
        _ => return Err(DbError::Sync("原队列播放模式无效".into())),
    })
}
fn entries(conn: &Connection, id: &str) -> DbResult<Vec<Entry>> {
    let mut read=conn.prepare("SELECT position,original_position,entry_id,track_id FROM queue_entries WHERE queue_id=?1 ORDER BY position")?;
    Ok(read
        .query_map([id], |r| {
            Ok(Entry {
                position: r.get(0)?,
                original_position: r.get(1)?,
                entry_id: r.get(2)?,
                track_id: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}
fn read_document(conn: &Connection) -> DbResult<Vec<QueueDocument>> {
    let mut read=conn.prepare("SELECT id,revision,created_at,selected_entry,ordering,total_count,play_mode FROM queues WHERE state='ready' ORDER BY id")?;
    let mut rows = read.query([])?;
    let mut result = Vec::new();
    let has_snapshots = table(conn, "queue_snapshots")?;
    let has_history = table(conn, "queue_history")?;
    if has_history && !table(conn, "queue_history_entries")? {
        return Err(DbError::Sync("原队列历史条目表缺失".into()));
    }
    while let Some(row) = rows.next()? {
        let mut doc = QueueDocument {
            id: row.get(0)?,
            revision: row.get(1)?,
            created_at: row.get(2)?,
            selected: row.get(3)?,
            ordering: row.get(4)?,
            total: row.get(5)?,
            mode: row.get(6)?,
            entries: Vec::new(),
            snapshots: BTreeMap::new(),
            history: Vec::new(),
        };
        doc.entries = entries(conn, &doc.id)?;
        let mut original = HashSet::new();
        let mut ids = HashSet::new();
        if doc.revision < 0
            || doc.total < 0
            || doc.total as usize != doc.entries.len()
            || !matches!(doc.ordering.as_str(), "original" | "shuffle")
        {
            return Err(DbError::Sync("原队列头与条目数量不一致".into()));
        }
        for (index, entry) in doc.entries.iter().enumerate() {
            if entry.position != index as i64
                || entry.original_position < 0
                || entry.original_position >= doc.total
                || !original.insert(entry.original_position)
                || entry.entry_id.is_empty()
                || !ids.insert(entry.entry_id.as_str())
            {
                return Err(DbError::Sync("原队列顺序或条目标识无效".into()));
            }
        }
        if doc
            .selected
            .as_ref()
            .is_some_and(|id| !ids.contains(id.as_str()))
        {
            return Err(DbError::Sync("原队列选中条目不存在".into()));
        }
        mode(doc.mode.as_deref())?;
        if has_snapshots {
            let mut read = conn.prepare(
                "SELECT entry_id,payload FROM queue_snapshots WHERE queue_id=?1 ORDER BY entry_id",
            )?;
            for row in read.query_map([&doc.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (id, raw) = row?;
                let value: Value = serde_json::from_str(&raw)?;
                if !value.is_object() {
                    return Err(DbError::Sync("原队列快照无效".into()));
                }
                doc.snapshots.insert(id, raw);
            }
        }
        if has_history {
            let mut read = conn.prepare(
                "SELECT id,revision,kind,payload FROM queue_history WHERE queue_id=?1 ORDER BY id",
            )?;
            for row in read.query_map([&doc.id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })? {
                let (id, revision, kind, payload) = row?;
                let value: Value = serde_json::from_str(&payload)?;
                if id <= 0
                    || revision < 0
                    || revision > doc.revision
                    || !value.is_object()
                    || !matches!(
                        kind.as_str(),
                        "insert" | "remove" | "move" | "order" | "clear"
                    )
                {
                    return Err(DbError::Sync("原队列撤销记录无效".into()));
                }
                mode(value["playMode"].as_str())?;
                let mut read=conn.prepare("SELECT position,original_position,entry_id,track_id,snapshot FROM queue_history_entries WHERE history_id=?1 ORDER BY position")?;
                let entries = read
                    .query_map([id], |r| {
                        Ok(HistoryEntry {
                            entry: Entry {
                                position: r.get(0)?,
                                original_position: r.get(1)?,
                                entry_id: r.get(2)?,
                                track_id: r.get(3)?,
                            },
                            snapshot: r.get(4)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                doc.history.push(History {
                    id,
                    revision,
                    kind,
                    payload,
                    entries,
                });
            }
        }
        result.push(doc);
    }
    Ok(result)
}

fn local_revision(conn: &Connection, id: &str) -> DbResult<Option<i64>> {
    Ok(conn
        .query_row("SELECT revision FROM queues WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?)
}
fn prior_import_matches(conn: &Connection, doc: &QueueDocument) -> DbResult<bool> {
    let matched:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM queues WHERE id=?1 AND source_kind='legacy' AND revision=?2 AND state='ready' AND ordering=?3 AND play_mode IS ?4 AND selected_entry IS ?5 AND total_count=?6 AND created_at=?7)",params![doc.id,doc.revision.max(1),doc.ordering,mode(doc.mode.as_deref())?,doc.selected,doc.total,doc.created_at],|r|r.get(0))?;
    if !matched || entries(conn, &doc.id)? != doc.entries {
        return Ok(false);
    }
    let snapshots = {
        let mut read =
            conn.prepare("SELECT entry_id,payload_json FROM queue_snapshots WHERE queue_id=?1")?;
        read.query_map([&doc.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?
    };
    let has_history: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM queue_history WHERE queue_id=?1)",
        [&doc.id],
        |r| r.get(0),
    )?;
    Ok(snapshots == doc.snapshots && !has_history)
}

fn history(
    tx: &Transaction<'_>,
    origin: &str,
    doc: &QueueDocument,
    local_revision: i64,
) -> DbResult<()> {
    let mut mapping = BTreeMap::new();
    for record in &doc.history {
        let known:Option<i64>=tx.query_row("SELECT local_id FROM legacy_queue_history_ids WHERE source_root=?1 AND source_id=?2 AND queue_id=?3",params![origin,record.id,doc.id],|r|r.get(0)).optional()?;
        // SQLite AUTOINCREMENT must reserve each mapped ID before rewriting predecessor links.
        let id = if let Some(id) = known {
            let owner: Option<String> = tx
                .query_row(
                    "SELECT queue_id FROM queue_history WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if owner.is_some() {
                return Err(DbError::Sync("队列撤销历史 ID 已被使用".into()));
            }
            tx.execute("INSERT INTO queue_history(id,queue_id,revision,kind,payload_json,created_at) VALUES(?1,?2,?3,?4,'{}',0)",params![id,doc.id,record.revision,record.kind])?;
            id
        } else {
            tx.execute("INSERT INTO queue_history(queue_id,revision,kind,payload_json,created_at) VALUES(?1,?2,?3,'{}',0)",params![doc.id,record.revision,record.kind])?;
            tx.last_insert_rowid()
        };
        mapping.insert(record.id, id);
        tx.execute("INSERT INTO legacy_queue_history_ids VALUES(?1,?2,?3,?4) ON CONFLICT(source_root,source_id) DO UPDATE SET queue_id=excluded.queue_id,local_id=excluded.local_id",params![origin,doc.id,record.id,id])?;
    }
    for record in &doc.history {
        let id = mapping[&record.id];
        let mut payload: Value = serde_json::from_str(&record.payload)?;
        payload["previousHistoryId"] = payload["previousHistoryId"]
            .as_i64()
            .and_then(|old| mapping.get(&old).copied())
            .map_or(Value::Null, Value::from);
        payload["playMode"] = mode(payload["playMode"].as_str())?.map_or(Value::Null, Value::from);
        let revision = if record.revision == doc.revision {
            local_revision
        } else {
            -record.revision.abs() - 1
        };
        tx.execute(
            "UPDATE queue_history SET revision=?2,payload_json=?3 WHERE id=?1",
            params![id, revision, payload.to_string()],
        )?;
        for item in &record.entries {
            let e = &item.entry;
            tx.execute(
                "INSERT INTO queue_history_entries VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    id,
                    e.position,
                    e.original_position,
                    e.entry_id,
                    e.track_id,
                    item.snapshot
                ],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn migrate(
    conn: &Connection,
    db: &TwilightDb,
    origin: &str,
    now: i64,
) -> DbResult<usize> {
    if !table(conn, "queues")? || !table(conn, "queue_entries")? {
        return Ok(0);
    }
    let documents = read_document(conn)?;
    let all_source_ids = {
        let mut read = conn.prepare("SELECT id FROM queues")?;
        read.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?
    };
    db.write(|tx|{
        let mut applied=0;
        for doc in documents {
            let baseline:Option<(Option<String>,Option<i64>)>=tx.query_row("SELECT source_document_json,applied_revision FROM legacy_queue_imports WHERE source_root=?1 AND queue_id=?2",params![origin,doc.id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let raw=serde_json::to_string(&doc)?;
            if baseline.as_ref().is_some_and(|(before,_)|before.as_ref()==Some(&raw)){continue;}
            let local=local_revision(tx,&doc.id)?;
            let compatible_old=baseline.is_none()&&local.is_some()&&prior_import_matches(tx,&doc)?;
            if let Some((_,revision))=&baseline {
                if local!=*revision{return Err(DbError::Sync("GPUI 队列已修改或删除，原版队列未覆盖本地内容".into()));}
            }else if local.is_some()&&!compatible_old{return Err(DbError::Sync("队列缺少共同导入基准，保留 GPUI 内容".into()));}
            let revision=if compatible_old{local.unwrap()}else{local.map_or(doc.revision.max(1),|r|r+1)};
            if !compatible_old {
                tx.execute("INSERT INTO queues(id,state,ordering,play_mode,selected_entry,total_count,revision,source_kind,source_meta_json,created_at,updated_at) VALUES(?1,'ready',?2,?3,?4,?5,?6,'legacy','{}',?7,?8) ON CONFLICT(id) DO UPDATE SET ordering=excluded.ordering,play_mode=excluded.play_mode,selected_entry=excluded.selected_entry,total_count=excluded.total_count,revision=excluded.revision,updated_at=excluded.updated_at",params![doc.id,doc.ordering,mode(doc.mode.as_deref())?,doc.selected,doc.total,revision,doc.created_at,now])?;
                tx.execute("DELETE FROM queue_entries WHERE queue_id=?1",[&doc.id])?;tx.execute("DELETE FROM queue_snapshots WHERE queue_id=?1",[&doc.id])?;
                for entry in &doc.entries {tx.execute("INSERT INTO queue_entries VALUES(?1,?2,?3,?4,?5)",params![doc.id,entry.position,entry.original_position,entry.entry_id,entry.track_id])?;}
                for (id,raw) in &doc.snapshots{tx.execute("INSERT INTO queue_snapshots VALUES(?1,?2,?3)",params![doc.id,id,raw])?;}
            }
            tx.execute("DELETE FROM queue_history WHERE queue_id=?1",[&doc.id])?;
            history(tx,origin,&doc,revision)?;
            tx.execute("INSERT INTO legacy_queue_imports VALUES(?1,?2,?3,?4) ON CONFLICT(source_root,queue_id) DO UPDATE SET source_document_json=excluded.source_document_json,applied_revision=excluded.applied_revision",params![origin,doc.id,raw,revision])?;
            applied+=1;
        }
        let known={let mut read=tx.prepare("SELECT queue_id,applied_revision FROM legacy_queue_imports WHERE source_root=?1 AND source_document_json IS NOT NULL")?;read.query_map([origin],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?)))?.collect::<Result<Vec<_>,_>>()?};
        for (id,expected) in known {
            if all_source_ids.contains(&id){continue;}
            let current=local_revision(tx,&id)?;
            if current.is_some(){
                let referenced:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM queue_references WHERE queue_id=?1)",[&id],|r|r.get(0))?;
                if current!=expected||referenced{return Err(DbError::Sync("原版已删除队列，GPUI 中仍有修改或引用".into()));}
                tx.execute("DELETE FROM queues WHERE id=?1",[&id])?;
            }
            tx.execute("UPDATE legacy_queue_imports SET source_document_json=NULL,applied_revision=NULL WHERE source_root=?1 AND queue_id=?2",params![origin,id])?;
        }
        Ok(applied)
    })
}
