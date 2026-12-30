//! Source-shaped playlist migration. Source envelopes and local record revisions are separate.
use crate::identity::{normalize_portable_library_path, reverse_playlist_path};
use crate::library::{bump_browse_revision_tx, now_epoch_ms};
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::Path,
};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMigrationReport {
    pub applied: usize,
    pub removed: usize,
    pub conflicts: usize,
    #[serde(default)]
    pub order_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMigrationConflict {
    pub source_root: String,
    pub playlist_id: String,
    pub source_revision: i64,
    pub source_document: Option<Value>,
    pub local_revision: Option<i64>,
    pub local_name: Option<String>,
    pub local_count: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Copy)]
pub enum PlaylistConflictResolution {
    KeepLocal,
    UseSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistReplacement {
    pub id: i64,
    pub name: String,
    pub can_restore: bool,
}

pub fn replacements(db: &TwilightDb) -> DbResult<Vec<PlaylistReplacement>> {
    db.read(|conn|{
        let mut stmt=conn.prepare("SELECT r.id,COALESCE(json_extract(r.header_json,'$.name'),p.name,r.playlist_id),p.revision IS r.replaced_revision FROM legacy_playlist_recovery r LEFT JOIN playlists p ON p.id=r.playlist_id WHERE r.restored=0 ORDER BY r.id DESC LIMIT 20")?;
        Ok(stmt.query_map([],|r|Ok(PlaylistReplacement{id:r.get(0)?,name:r.get(1)?,can_restore:r.get(2)?}))?.collect::<Result<Vec<_>,_>>()?)
    })
}

fn table(conn: &Connection, name: &str) -> DbResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?1 AND type IN ('table','view'))",
        [name],
        |r| r.get(0),
    )?)
}

fn source_name(root: &Path) -> DbResult<String> {
    Ok(fs::canonicalize(root)?
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase())
}

/// Reads a consistent SQLite snapshot; JSON is used only before SQLite becomes authoritative.
pub fn migrate_from_userdata(db: &TwilightDb, root: &Path) -> DbResult<PlaylistMigrationReport> {
    let view=crate::legacy_sqlite_snapshot::Snapshot::open(&root.join("music-library.sqlite"))?;
    migrate_with_snapshot(db,root,view.as_ref().map(|s|s.path()))
}
pub(crate) fn migrate_with_snapshot(db:&TwilightDb,root:&Path,sqlite:Option<&Path>)->DbResult<PlaylistMigrationReport>{
    let origin=source_name(root)?;
    if let Some(sqlite)=sqlite{
        let conn = Connection::open_with_flags(
            sqlite,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA busy_timeout=2000;")?;
        let read = conn.unchecked_transaction()?;
        if table(&read, "personal_preference_playlists")? {
            let envelope: Option<(i64,String,String)> = read.query_row("SELECT revision,payload,default_id FROM personal_preference_playlists WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            if let Some((revision, payload, default_id)) = envelope {
                let mut lists: Vec<Value> = serde_json::from_str(&payload)?;
                validate(&read, &lists)?;
                if !lists
                    .iter()
                    .any(|p| p["id"].as_str() == Some(default_id.as_str()))
                {
                    return Err(DbError::Sync("默认收藏权威文档损坏".into()));
                }
                reconcile_favorites(&read, &mut lists, &default_id)?;
                hydrate_source_snapshots(&read, &mut lists)?;
                read.commit()?;
                return apply(db, &origin, "sqlite", revision, &lists, Some(&default_id));
            }
        }
        read.commit()?;
    }
    let authority: Option<String> = db.read(|conn| {
        Ok(conn
            .query_row(
                "SELECT source_kind FROM legacy_playlist_sources WHERE source_root=?1",
                [&origin],
                |r| r.get(0),
            )
            .optional()?)
    })?;
    if authority.as_deref() == Some("sqlite") {
        return Err(DbError::Sync(
            "原版歌单 SQLite 权威文档暂不可用；未使用旧 JSON 覆盖，请恢复后重试".into(),
        ));
    }
    let file = root.join("playlists.json");
    if !file.is_file() {
        return Ok(PlaylistMigrationReport::default());
    }
    let first = fs::read(&file)?;
    let second = fs::read(&file)?;
    if first != second {
        return Err(DbError::Sync("读取期间原歌单发生变化，请重试".into()));
    }
    let document: Value = serde_json::from_slice(&first)?;
    let revision = if document.is_array() {
        0
    } else {
        document["revision"]
            .as_i64()
            .filter(|r| *r >= 0)
            .ok_or_else(|| DbError::Sync("原歌单修订号无效".into()))?
    };
    let lists = document
        .as_array()
        .or_else(|| document["data"].as_array())
        .ok_or_else(|| DbError::Sync("原歌单不是完整数组".into()))?;
    apply(db, &origin, "json", revision, lists, None)
}

fn timestamp(conn: &Connection, value: Option<&Value>, fallback: i64) -> DbResult<i64> {
    match value {
        None | Some(Value::Null) => Ok(fallback),
        Some(Value::Number(n)) => n
            .as_i64()
            .ok_or_else(|| DbError::Sync("歌单时间单位必须是整数毫秒".into())),
        Some(Value::String(s)) => {
            let value: Option<i64> = conn.query_row(
                "SELECT CAST(round(unixepoch(?1,'subsec')*1000.0) AS INTEGER)",
                [s],
                |r| r.get(0),
            )?;
            value.ok_or_else(|| DbError::Sync(format!("无效的歌单时间：{s}")))
        }
        _ => Err(DbError::Sync("无效的歌单时间类型".into())),
    }
}

#[derive(Clone)]
struct Member {
    id: String,
    entry_id: Option<String>,
    snapshot: Option<Value>,
    external: Option<Value>,
}

fn members(doc: &Value) -> DbResult<Vec<Member>> {
    if let Some(imported) = doc.get("imported").filter(|v| !v.is_null()) {
        let entries = imported["entries"]
            .as_array()
            .ok_or_else(|| DbError::Sync("外部歌单缺少 entries".into()))?;
        let mut seen = HashSet::new();
        return entries.iter().map(|entry|{
            let id=entry["entryId"].as_str().filter(|s|!s.is_empty()).ok_or_else(||DbError::Sync("外部歌单条目标识无效".into()))?;
            if !seen.insert(id){return Err(DbError::Sync("外部歌单条目标识重复".into()));}
            if entry["position"].as_u64().is_none() || !entry["original"].is_object() || !entry["resolution"].is_object() {return Err(DbError::Sync("外部歌单条目不完整".into()));}
            let resolved=&entry["resolution"]["track"];
            let snapshot=if resolved.is_object(){resolved.clone()}else{
                let original=&entry["original"];
                json!({"id":id,"title":original["title"].as_str().unwrap_or(id),"artist":original["artist"].as_str().unwrap_or(""),"album":original["album"].as_str().unwrap_or(""),"duration":original["duration"].as_f64().unwrap_or(0.),"cover":original["cover"],"source":"playlist-import","filePath":"","externalEntry":{"entryId":id,"state":entry["resolution"]["state"]}})
            };
            let track_id=snapshot["id"].as_str().filter(|s|!s.is_empty()).ok_or_else(||DbError::Sync("外部歌单歌曲标识无效".into()))?.to_owned();
            Ok(Member{id:track_id,entry_id:Some(id.into()),snapshot:Some(snapshot),external:Some(entry.clone())})
        }).collect();
    }
    if let Some(ids) = doc.get("trackIds") {
        let ids = ids
            .as_array()
            .ok_or_else(|| DbError::Sync("trackIds 必须是数组".into()))?;
        return ids
            .iter()
            .map(|id| {
                let id = id
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| DbError::Sync("歌单歌曲标识无效".into()))?;
                let snapshot = doc.get("trackSnapshots").and_then(|s| s.get(id)).cloned();
                if let Some(snapshot) = &snapshot
                    && (!snapshot.is_object() || snapshot["id"].as_str() != Some(id))
                {
                    return Err(DbError::Sync("歌单快照与原曲目 ID 不一致".into()));
                }
                Ok(Member {
                    id: id.into(),
                    entry_id: None,
                    snapshot,
                    external: None,
                })
            })
            .collect();
    }
    let tracks = doc
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| DbError::Sync("歌单缺少成员数组".into()))?;
    tracks
        .iter()
        .map(|track| {
            let id = track["id"]
                .as_str()
                .or_else(|| track.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| DbError::Sync("旧歌单歌曲标识无效".into()))?;
            Ok(Member {
                id: id.into(),
                entry_id: track["entryId"].as_str().map(str::to_owned),
                snapshot: track.is_object().then(|| track.clone()),
                external: None,
            })
        })
        .collect()
}

/// Stage matching and migration use the same occurrence representation.
pub(crate) fn import_entry_snapshot(entry:&Value)->DbResult<(String,Value,String)>{
    let mut rows=members(&json!({"imported":{"entries":[entry]}}))?;
    let item=rows.pop().ok_or_else(||DbError::invalid_arg("外部歌单缺少条目"))?;
    let snapshot=item.snapshot.ok_or_else(||DbError::invalid_arg("外部歌单缺少曲目信息"))?;
    let source=track_source(&item.id,&snapshot); Ok((item.id,snapshot,source))
}
fn validate(tx: &Connection, lists: &[Value]) -> DbResult<()> {
    let mut ids = HashSet::new();
    for doc in lists {
        let id = doc["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DbError::Sync("歌单缺少 ID".into()))?;
        if !ids.insert(id) {
            return Err(DbError::Sync("歌单 ID 重复".into()));
        }
        if doc["name"].as_str().is_none() {
            return Err(DbError::Sync("歌单缺少名称".into()));
        }
        if doc["transient"] == true {
            return Err(DbError::Sync("暂存外部歌单不属于持久化文档".into()));
        }
        timestamp(tx, doc.get("createdAt"), 0)?;
        timestamp(tx, doc.get("updatedAt"), 0)?;
        members(doc)?;
    }
    Ok(())
}

pub(crate) fn local_revision(tx: &Connection, id: &str) -> DbResult<Option<i64>> {
    Ok(tx
        .query_row("SELECT revision FROM playlists WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?)
}

fn apply(
    db: &TwilightDb,
    origin: &str,
    kind: &str,
    source_revision: i64,
    lists: &[Value],
    default_id: Option<&str>,
) -> DbResult<PlaylistMigrationReport> {
    if source_revision < 0 {
        return Err(DbError::Sync("歌单源修订号不能为负数".into()));
    }
    let now = now_epoch_ms();
    db.write(|tx|{
        validate(tx,lists)?;
        let mut report=PlaylistMigrationReport::default();
        let mut incoming:Vec<(String,Option<Value>)>=lists.iter().map(|doc|(doc["id"].as_str().unwrap().to_owned(),Some(doc.clone()))).collect();
        let incoming_ids:HashSet<_>=incoming.iter().map(|(id,_)|id.clone()).collect();
        let known={let mut stmt=tx.prepare("SELECT playlist_id FROM legacy_playlist_imports WHERE source_root=?1")?;stmt.query_map([origin],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?};
        for id in known {if !incoming_ids.contains(&id){incoming.push((id,None));}}
        for (id,document) in incoming {
            let encoded=document.as_ref().map(Value::to_string);
            let previous:Option<(Option<String>,Option<i64>,bool,Option<String>)>=tx.query_row("SELECT source_document_json,applied_revision,keep_local,conflict FROM legacy_playlist_imports WHERE source_root=?1 AND playlist_id=?2",params![origin,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            let local=local_revision(tx,&id)?;
            let previous_document=previous.as_ref().and_then(|(old,_,_,_)|old.as_deref()).map(serde_json::from_str::<Value>).transpose()?;
            let unchanged=previous.is_some() && previous_document==document;
            if unchanged { if previous.as_ref().is_some_and(|(_,_,_,conflict)|conflict.is_some()){report.conflicts+=1;} continue; }
            let keep=previous.as_ref().is_some_and(|(_,_,keep,_)|*keep);
            let base=previous.as_ref().and_then(|(_,revision,_,_)|*revision);
            let safe=if previous.is_some(){base==local}else{local.is_none()};
            let conflict=if keep {None}else if !safe {Some(if local.is_none(){"GPUI 已删除此歌单"}else if previous.is_none(){"GPUI 中已有相同 ID，缺少共同导入基准"}else{"GPUI 歌单已修改，保留本地内容"})}else{None};
            let mut applied=base;
            if safe && !keep {
                if let Some(doc)=&document {
                    applied=Some(write_document(tx,doc,default_id,now)?); report.applied+=1;
                }else if local.is_some(){tx.execute("DELETE FROM playlists WHERE id=?1",[&id])?;applied=None;report.removed+=1;}
            }
            if conflict.is_some(){report.conflicts+=1;}
            tx.execute("INSERT INTO legacy_playlist_imports(source_root,playlist_id,source_revision,source_document_json,applied_revision,keep_local,conflict,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(source_root,playlist_id) DO UPDATE SET source_revision=excluded.source_revision,source_document_json=excluded.source_document_json,applied_revision=excluded.applied_revision,keep_local=excluded.keep_local,conflict=excluded.conflict,updated_at=excluded.updated_at",params![origin,id,source_revision,encoded,applied,keep,conflict,now])?;
        }
        let order=lists.iter().map(|doc|doc["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        report.order_changed=crate::playlist_order::import_tx(tx,origin,&order)?;
        tx.execute("INSERT INTO legacy_playlist_sources(source_root,source_kind,source_revision,document_json,updated_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(source_root) DO UPDATE SET source_kind=excluded.source_kind,source_revision=excluded.source_revision,document_json=excluded.document_json,updated_at=excluded.updated_at",params![origin,kind,source_revision,serde_json::to_string(lists)?,now])?;
        if report.applied+report.removed>0 || report.order_changed {bump_browse_revision_tx(tx,"playlists",now)?;}
        Ok(report)
    })
}

pub(crate) fn write_document(
    tx: &Transaction<'_>,
    doc: &Value,
    default_id: Option<&str>,
    now: i64,
) -> DbResult<i64> {
    let id = doc["id"].as_str().unwrap();
    let created = timestamp(tx, doc.get("createdAt"), now)?;
    let updated = timestamp(tx, doc.get("updatedAt"), created)?;
    let is_default = doc["isDefault"] == true || default_id == Some(id);
    let imported = doc.get("imported").is_some_and(|v| !v.is_null());
    let kind = if imported {
        "imported"
    } else if doc["kind"] == "aggregate" || doc.get("aggregateRule").is_some_and(|v| !v.is_null()) {
        "aggregate"
    } else {
        "manual"
    };
    let mut metadata = doc.clone();
    for key in [
        "id",
        "name",
        "kind",
        "description",
        "cover",
        "isDefault",
        "createdAt",
        "updatedAt",
        "tracks",
        "trackIds",
        "trackSnapshots",
        "aggregateRule",
        "externalSourcePath",
    ] {
        metadata.as_object_mut().unwrap().remove(key);
    }
    if let Some(data) = metadata.get_mut("imported").and_then(Value::as_object_mut) {
        data.remove("entries");
    }
    let revision = local_revision(tx, id)?.unwrap_or(0) + 1;
    let existing = {
        let mut stmt=tx.prepare("SELECT track_id,entry_id,added_at FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;
        stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?
    };
    let mut buckets: HashMap<String, VecDeque<(String, i64)>> = HashMap::new();
    for (track, entry, added) in existing {
        buckets.entry(track).or_default().push_back((entry, added));
    }
    tx.execute("INSERT INTO playlists(id,name,kind,description,cover_ref,is_favorites_backing,aggregate_rule_json,external_source_path,revision,created_at,updated_at,metadata_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET name=excluded.name,kind=excluded.kind,description=excluded.description,cover_ref=excluded.cover_ref,is_favorites_backing=excluded.is_favorites_backing,aggregate_rule_json=excluded.aggregate_rule_json,external_source_path=excluded.external_source_path,revision=excluded.revision,created_at=excluded.created_at,updated_at=excluded.updated_at,metadata_json=excluded.metadata_json",params![id,doc["name"].as_str(),kind,doc["description"].as_str().unwrap_or(""),doc["cover"].as_str(),is_default,doc.get("aggregateRule").filter(|v|!v.is_null()).map(Value::to_string),doc["externalSourcePath"].as_str(),revision,created,updated,metadata.to_string()])?;
    tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1", [id])?;
    for (position, member) in members(doc)?.into_iter().enumerate() {
        let old = buckets.get_mut(&member.id).and_then(VecDeque::pop_front);
        let entry = member
            .entry_id
            .or_else(|| old.as_ref().map(|(id, _)| id.clone()))
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let added = old.map_or(updated, |(_, added)| added);
        let snapshot = member.snapshot;
        let source = track_source(&member.id, snapshot.as_ref().unwrap_or(&Value::Null));
        let path = normalize_portable_library_path(
            snapshot
                .as_ref()
                .and_then(|s| s["filePath"].as_str())
                .unwrap_or(""),
        );
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![id,position as i64,entry,member.id,source,path,reverse_playlist_path(&path),snapshot.map(|s|s.to_string()),added,member.external.map(|v|v.to_string())])?;
    }
    tx.execute(
        "DELETE FROM version_playlist_sources WHERE playlist_id=?1",
        [id],
    )?;
    if let Some(snapshots) = doc.get("trackSnapshots").filter(|v| v.is_object()) {
        tx.execute("INSERT INTO version_playlist_sources SELECT ?1,j.key,j.id,
           CASE WHEN NOT EXISTS(SELECT 1 FROM playlist_items i WHERE i.playlist_id=?1 AND i.track_id=j.key AND json(i.snapshot_json)=json(j.value)) THEN j.value END
           FROM json_each(?2) j",params![id,snapshots.to_string()])?;
    }
    Ok(revision)
}

pub fn conflicts(db: &TwilightDb) -> DbResult<Vec<PlaylistMigrationConflict>> {
    db.read(|conn|{
        let mut stmt=conn.prepare("SELECT i.source_root,i.playlist_id,i.source_revision,i.source_document_json,p.revision,i.conflict,p.name,(SELECT COUNT(*) FROM playlist_items WHERE playlist_id=i.playlist_id) FROM legacy_playlist_imports i LEFT JOIN playlists p ON p.id=i.playlist_id WHERE i.conflict IS NOT NULL ORDER BY i.source_root,i.playlist_id")?;
        let mut rows=stmt.query([])?;let mut result=Vec::new();
        while let Some(r)=rows.next()?{result.push(PlaylistMigrationConflict{source_root:r.get(0)?,playlist_id:r.get(1)?,source_revision:r.get(2)?,source_document:r.get::<_,Option<String>>(3)?.as_deref().map(serde_json::from_str).transpose()?,local_revision:r.get(4)?,reason:r.get(5)?,local_name:r.get(6)?,local_count:r.get::<_,i64>(7)? as usize});}
        Ok(result)
    })
}

/// Caller presents the exact conflict token. A changed source/local record requires a fresh review.
pub fn resolve_conflict(
    db: &TwilightDb,
    conflict: &PlaylistMigrationConflict,
    choice: PlaylistConflictResolution,
) -> DbResult<Option<i64>> {
    db.write(|tx|{
        let row:Option<(i64,Option<String>,Option<String>)>=tx.query_row("SELECT source_revision,source_document_json,conflict FROM legacy_playlist_imports WHERE source_root=?1 AND playlist_id=?2",params![conflict.source_root,conflict.playlist_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let (revision,document,reason)=row.ok_or_else(||DbError::NotFound("迁移冲突已不存在".into()))?;
        let document:Option<Value>=document.as_deref().map(serde_json::from_str).transpose()?;
        if revision!=conflict.source_revision||document!=conflict.source_document||reason.is_none()||local_revision(tx,&conflict.playlist_id)?!=conflict.local_revision {return Err(DbError::Sync("迁移冲突已变化，请重新读取".into()));}
        let now=now_epoch_ms();let mut applied=conflict.local_revision;let mut recovery=None;
        if matches!(choice,PlaylistConflictResolution::UseSource){
            recovery=Some(retain_recovery(tx,&conflict.source_root,&conflict.playlist_id,now)?);
            if let Some(doc)=&document{applied=Some(write_document(tx,doc,None,now)?);}else{tx.execute("DELETE FROM playlists WHERE id=?1",[&conflict.playlist_id])?;applied=None;}
            tx.execute("UPDATE legacy_playlist_recovery SET replaced_revision=?2 WHERE id=?1",params![recovery,applied])?;
            bump_browse_revision_tx(tx,"playlists",now)?;
        }
        tx.execute("UPDATE legacy_playlist_imports SET applied_revision=?3,keep_local=?4,conflict=NULL,updated_at=?5 WHERE source_root=?1 AND playlist_id=?2",params![conflict.source_root,conflict.playlist_id,applied,matches!(choice,PlaylistConflictResolution::KeepLocal),now])?;
        Ok(recovery)
    })
}

fn retain_recovery(tx: &Transaction<'_>, origin: &str, id: &str, now: i64) -> DbResult<i64> {
    let (header,items)=capture_contents(tx,id)?;
    tx.execute("INSERT INTO legacy_playlist_recovery(source_root,playlist_id,header_json,items_json,created_at) VALUES(?1,?2,?3,?4,?5)",params![origin,id,header,items,now])?;
    Ok(tx.last_insert_rowid())
}

pub(crate) fn capture_contents(tx:&Transaction<'_>,id:&str)->DbResult<(Option<String>,String)>{
    let header:Option<String>=tx.query_row("SELECT json_object('id',id,'name',name,'kind',kind,'description',description,'cover_ref',cover_ref,'is_favorites_backing',is_favorites_backing,'aggregate_rule_json',aggregate_rule_json,'external_source_path',external_source_path,'revision',revision,'created_at',created_at,'updated_at',updated_at,'metadata_json',metadata_json) FROM playlists WHERE id=?1",[id],|r|r.get(0)).optional()?;
    let items:String=tx.query_row("SELECT json_group_array(json(row)) FROM (SELECT json_object('position',position,'entry_id',entry_id,'track_id',track_id,'source',source,'portable_path',portable_path,'portable_path_rev',portable_path_rev,'snapshot_json',snapshot_json,'added_at',added_at,'external_entry_json',external_entry_json) AS row FROM playlist_items WHERE playlist_id=?1 ORDER BY position)",[id],|r|r.get(0))?;
    Ok((header,items))
}

/// Restore the exact pre-replacement header/members only while the result remains untouched.
pub fn restore_replacement(db: &TwilightDb, recovery_id: i64) -> DbResult<()> {
    db.write(|tx|{
        let row:Option<(String,String,Option<String>,String,Option<i64>,bool)>=tx.query_row("SELECT source_root,playlist_id,header_json,items_json,replaced_revision,restored FROM legacy_playlist_recovery WHERE id=?1",[recovery_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).optional()?;
        let (origin,id,header,items,expected,restored)=row.ok_or_else(||DbError::NotFound("迁移恢复记录不存在".into()))?;
        if restored||local_revision(tx,&id)?!=expected{return Err(DbError::Sync("歌单已再次修改，无法直接撤销此替换".into()));}
        restore_contents(tx,&id,header,&items,expected)?;
        tx.execute("UPDATE legacy_playlist_recovery SET restored=1 WHERE id=?1",[recovery_id])?;
        tx.execute("UPDATE legacy_playlist_imports SET keep_local=1,conflict=NULL WHERE source_root=?1 AND playlist_id=?2",params![origin,id])?;
        bump_browse_revision_tx(tx,"playlists",now_epoch_ms())?;Ok(())
    })
}

pub(crate) fn restore_contents(tx:&Transaction<'_>,id:&str,header:Option<String>,items:&str,expected:Option<i64>)->DbResult<()>{
        tx.execute("DELETE FROM playlists WHERE id=?1",[id])?;
        if let Some(header)=header {
            let v:Value=serde_json::from_str(&header)?;
            tx.execute("INSERT INTO playlists(id,name,kind,description,cover_ref,is_favorites_backing,aggregate_rule_json,external_source_path,revision,created_at,updated_at,metadata_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",params![id,v["name"].as_str(),v["kind"].as_str(),v["description"].as_str(),v["cover_ref"].as_str(),v["is_favorites_backing"].as_i64(),v["aggregate_rule_json"].as_str(),v["external_source_path"].as_str(),expected.unwrap_or(0).max(v["revision"].as_i64().unwrap_or(0))+1,v["created_at"].as_i64(),v["updated_at"].as_i64(),v["metadata_json"].as_str()])?;
            for item in serde_json::from_str::<Vec<Value>>(&items)? {
                tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![id,item["position"].as_i64(),item["entry_id"].as_str(),item["track_id"].as_str(),item["source"].as_str(),item["portable_path"].as_str(),item["portable_path_rev"].as_str(),item["snapshot_json"].as_str(),item["added_at"].as_i64(),item["external_entry_json"].as_str()])?;
            }
        }
        Ok(())
}

pub fn track_source(id: &str, snapshot: &Value) -> String {
    if let Some(source) = snapshot["source"].as_str().filter(|s| !s.is_empty()) {
        return source.trim().to_lowercase();
    }
    if id.starts_with(['/', '\\'])
        || (id.as_bytes().get(1) == Some(&b':')
            && matches!(id.as_bytes().get(2), Some(b'/' | b'\\')))
    {
        return "local".into();
    }
    id.split_once(':')
        .filter(|(source, _)| !source.is_empty())
        .map(|(source, _)| source.trim().to_lowercase())
        .unwrap_or_else(|| "local".into())
}

pub fn source_key(track: &Value) -> DbResult<String> {
    let id = track["id"]
        .as_str()
        .ok_or_else(|| DbError::Sync("歌曲快照缺少 ID".into()))?;
    let source = track_source(id, track);
    if source != "local" {
        let key = if source == "ncm" {
            track.get("ncmSongId").filter(|v| !v.is_null()).map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| selector_json(v))
            })
        } else {
            None
        };
        return Ok(json!([
            source,
            key.unwrap_or_else(|| id.strip_prefix(&format!("{source}:")).unwrap_or(id).into())
        ])
        .to_string());
    }
    let mut path = track["filePath"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .replace('\\', "/");
    if path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.as_bytes().get(1) == Some(&b':')
        && path.as_bytes().get(2) == Some(&b'/')
    {
        path = path.to_lowercase();
    }
    let parts = json!(["local", path, track["subTrack"], track["cueRange"]]);
    Ok(selector_json(&parts))
}

// JSON.stringify writes integral seconds as 1, never 1.0. Preserve property order
// and use its decimal/exponent switch for fractional CUE frame times too.
pub(crate) fn selector_json(value: &Value) -> String {
    match value {
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(selector_json).collect::<Vec<_>>().join(",")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), selector_json(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap();
            if f == 0.0 {
                return "0".into();
            }
            let n = n.to_string();
            let (negative, n) = n.strip_prefix('-').map_or(("", n.as_str()), |s| ("-", s));
            let (mantissa, exponent) = n
                .split_once(['e', 'E'])
                .map_or((n, 0), |(m, e)| (m, e.parse::<i32>().unwrap()));
            let decimal = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exponent;
            let original = mantissa.replace('.', "");
            let digits = original.trim_start_matches('0');
            let decimal = decimal - (original.len() - digits.len()) as i32;
            let digits = digits.trim_end_matches('0');
            if decimal <= -6 || decimal > 21 {
                let rest = &digits[1..];
                let dot = if rest.is_empty() { "" } else { "." };
                format!("{negative}{}{dot}{rest}e{:+}", &digits[..1], decimal - 1)
            } else if decimal <= 0 {
                format!("{negative}0.{}{digits}", "0".repeat((-decimal) as usize))
            } else if decimal as usize >= digits.len() {
                format!(
                    "{negative}{digits}{}",
                    "0".repeat(decimal as usize - digits.len())
                )
            } else {
                let (a, b) = digits.split_at(decimal as usize);
                format!("{negative}{a}.{b}")
            }
        }
        _ => value.to_string(),
    }
}

fn library_snapshot(conn: &Connection, id: &str) -> DbResult<Option<Value>> {
    if !table(conn, "tracks")? {
        return Ok(None);
    }
    let raw: Option<String> = conn
        .query_row("SELECT payload FROM tracks WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    raw.map(|raw| {
        let mut value: Value = serde_json::from_str(&raw)?;
        if !value.is_object() {
            return Err(DbError::Sync("原歌曲 payload 无效".into()));
        }
        value["id"] = id.into();
        if !value["source"].is_string() {
            value["source"] = "local".into();
        }
        value.as_object_mut().unwrap().remove("queueEntryId");
        Ok(value)
    })
    .transpose()
}

fn hydrate_source_snapshots(conn: &Connection, lists: &mut [Value]) -> DbResult<()> {
    for doc in lists {
        if doc.get("imported").is_some_and(|v| !v.is_null()) {
            continue;
        }
        let Some(ids) = doc["trackIds"].as_array().cloned() else {
            continue;
        };
        let mut snapshots = doc["trackSnapshots"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for id in ids.iter().filter_map(Value::as_str) {
            if !snapshots.contains_key(id)
                && let Some(snapshot) = library_snapshot(conn, id)?
            {
                snapshots.insert(id.into(), snapshot);
            }
        }
        if !snapshots.is_empty() {
            doc["trackSnapshots"] = Value::Object(snapshots);
        }
    }
    Ok(())
}

#[derive(Clone)]
struct CatalogSource {
    key: String,
    provider: String,
    track_id: String,
    recording: String,
    snapshot: Value,
}

fn target_key(conn: &Connection, recording: &str) -> DbResult<String> {
    if table(conn, "metadata_identity_links")? {
        let target:Option<String>=conn.query_row("SELECT target_id FROM metadata_identity_links WHERE entity_id=?1 AND kind='recording' AND state='confirmed'",[recording],|r|r.get(0)).optional()?;
        if let Some(target) = target {
            if table(conn, "metadata_entities")? {
                let kind: Option<String> = conn
                    .query_row(
                        "SELECT kind FROM metadata_entities WHERE id=?1",
                        [&target],
                        |r| r.get(0),
                    )
                    .optional()?;
                if kind.as_deref() != Some("recording") {
                    return Err(DbError::Sync("收藏身份类型不匹配".into()));
                }
            }
            return Ok(json!(["identity", "recording", target]).to_string());
        }
    }
    Ok(json!(["entity", "recording", recording]).to_string())
}

/// Mirrors the reference preferencesPlaylistsLoad projection while retaining original occurrence order.
pub(crate) fn reconcile_favorites(conn: &Connection, lists: &mut [Value], default_id: &str) -> DbResult<()> {
    let doc = lists.iter_mut().find(|p| p["id"] == default_id).unwrap();
    doc["isDefault"] = true.into();
    if !doc["trackIds"].is_array()
        || !table(conn, "catalog_sources")?
        || !table(conn, "personal_preference_values")?
    {
        return Ok(());
    }
    let mut sources = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT source_key,provider,track_id,recording_id,payload FROM catalog_sources ORDER BY id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        sources.push(CatalogSource {
            key: r.get(0)?,
            provider: r.get(1)?,
            track_id: r.get(2)?,
            recording: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            snapshot: serde_json::from_str(&r.get::<_, String>(4)?)?,
        });
    }
    let by_key: HashMap<_, _> = sources.iter().map(|s| (s.key.as_str(), s)).collect();
    let mut states = HashMap::new();
    let mut stmt=conn.prepare("SELECT target_key,state FROM personal_preference_values WHERE profile_id='default' AND kind='recording'")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        states.insert(r.get::<_, String>(0)?, r.get::<_, String>(1)?);
    }
    let mut represented = HashSet::new();
    let mut ids = Vec::new();
    let mut snapshots = doc["trackSnapshots"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    for id in doc["trackIds"].as_array().unwrap() {
        let id = id
            .as_str()
            .ok_or_else(|| DbError::Sync("收藏歌曲标识无效".into()))?;
        let snapshot = if let Some(value) = snapshots.get(id) {
            Some(value.clone())
        } else if let Some(value) = library_snapshot(conn, id)? {
            Some(value)
        } else {
            let matches = sources
                .iter()
                .filter(|s| s.track_id == id)
                .collect::<Vec<_>>();
            (matches.len() == 1).then(|| matches[0].snapshot.clone())
        };
        if let Some(snapshot) = &snapshot {
            if snapshot["id"] != id {
                return Err(DbError::Sync("收藏快照与原曲目 ID 不一致".into()));
            }
            if let Some(source) = by_key.get(source_key(snapshot)?.as_str()) {
                let key = target_key(conn, &source.recording)?;
                if let Some(state) = states.get(&key) {
                    if state != "favorite" {
                        snapshots.remove(id);
                        continue;
                    }
                    represented.insert(key);
                }
            }
        }
        ids.push(Value::String(id.into()));
        if let Some(snapshot) = snapshot {
            snapshots.insert(id.into(), snapshot);
        }
    }
    for source in &sources {
        if source.recording.is_empty() {
            continue;
        }
        let key = target_key(conn, &source.recording)?;
        if represented.contains(&key) || states.get(&key).map(String::as_str) != Some("favorite") {
            continue;
        }
        let mut snapshot = source.snapshot.clone();
        if source.provider == "local" {
            if let Some(current) = library_snapshot(conn, &source.track_id)?
                && source_key(&current)? == source.key
            {
                snapshot = current;
            } else {
                let key: Vec<Value> = serde_json::from_str(&source.key)?;
                snapshot["filePath"] = key.get(1).cloned().unwrap_or_default();
                for (index, name) in [(2, "subTrack"), (3, "cueRange")] {
                    if let Some(value) = key.get(index).filter(|v| !v.is_null()) {
                        snapshot[name] = value.clone();
                    }
                }
            }
        }
        let id = snapshot["id"]
            .as_str()
            .ok_or_else(|| DbError::Sync("收藏来源缺少歌曲 ID".into()))?
            .to_owned();
        if ids.iter().any(|v| v == &id) {
            continue;
        }
        ids.push(id.clone().into());
        snapshots.insert(id, snapshot);
        represented.insert(key);
    }
    doc["trackIds"] = ids.into();
    if snapshots.is_empty() {
        doc.as_object_mut().unwrap().remove("trackSnapshots");
    } else {
        doc["trackSnapshots"] = Value::Object(snapshots);
    }
    Ok(())
}
