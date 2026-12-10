//! Transactional persistence for the portable v1/v2 personal data format.
pub mod codec;

mod documents;

mod music;
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
pub const DOMAINS: [&str; 11] = [
    "library",
    "playlists",
    "queue",
    "playback",
    "lyrics",
    "bookmarks",
    "radio",
    "podcasts",
    "statistics",
    "versions",
    "music",
];
pub const LIMIT: usize = 180 * 1024 * 1024;
pub fn initialize_origin(db: &TwilightDb) -> DbResult<String> {
    db.write(|tx| {
        let stored: Option<String> = tx
            .query_row(
                "SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-origin'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(s) = stored {
            return Ok(serde_json::from_str(&s)?);
        }
        let id = uuid::Uuid::new_v4().to_string();
        documents::kv(
            tx,
            "backup:music-origin",
            &json!(id),
            crate::library::now_epoch_ms(),
        )?;
        Ok(id)
    })
}
fn rows(
    c: &Connection,
    domains: &BTreeSet<String>,
    files: &Map<String, Value>,
    origin: &str,
) -> DbResult<Map<String, Value>> {
    let mut result = Map::new();
    for k in DOMAINS {
        if !domains.contains(k) {
            continue;
        }
        let v = match k {
            "library" => documents::library(c)?,
            "playlists" => {
                let mut p = documents::playlists(c)?;
                for pl in p.as_array_mut().unwrap() {
                    if pl["isDefault"] == true {
                        pl["trackIds"] = json!([]);
                        for f in [
                            "trackSnapshots",
                            "imported",
                            "hiddenSources",
                            "variantPreferences",
                        ] {
                            pl.as_object_mut().unwrap().remove(f);
                        }
                    }
                }
                p
            }
            "queue" => documents::queue(c)?,
            "bookmarks" => {
                if !c.query_row("SELECT EXISTS(SELECT 1 FROM bookmarks) OR EXISTS(SELECT 1 FROM app_kv_domains WHERE domain='backup:bookmark-threshold')",[],|r|r.get::<_,bool>(0))? {continue}
                documents::bookmarks(c)?
            }
            "statistics" => documents::stats(c)?,
            "versions" => {
                if !c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM app_kv_domains WHERE domain='core:versions')",
                    [],
                    |r| r.get::<_, bool>(0),
                )? {
                    continue;
                }
                documents::versions(c)?
            }
            "music" => {
                let pl = documents::playlists(c)?;
                music::Shadow::current(c, origin, &pl)?
                    .invoke("export", json!({"maxBytes":LIMIT}))?
            }
            "playback" => match files.get(k) {
                None => continue,
                Some(doc) => expand_playback(c, doc)?,
            },
            _ => match files.get(k) {
                None => continue,
                Some(doc) => doc.clone(),
            },
        };
        result.insert(k.into(), v);
    }
    Ok(result)
}
fn expand_playback(c: &Connection, doc: &Value) -> DbResult<Value> {
    if doc.is_null() {
        return Ok(Value::Null);
    }
    let mut v = doc.clone();
    let o = v
        .as_object_mut()
        .ok_or_else(|| DbError::invalid_arg("播放会话格式无效"))?;
    if let Some(q) = o.remove("libraryQueue").filter(Value::is_object) {
        let (items, _, idx) = documents::queue_entries(
            c,
            q["id"]
                .as_str()
                .ok_or_else(|| DbError::invalid_arg("无效的队列引用"))?,
            q["revision"]
                .as_i64()
                .ok_or_else(|| DbError::invalid_arg("无效的队列修订号"))?,
        )?;
        let track = items
            .get(idx)
            .cloned()
            .ok_or_else(|| DbError::invalid_arg("播放会话没有当前曲目"))?;
        if q["index"].as_u64() != Some(idx as u64)
            || q["entryId"] != track["queueEntryId"]
            || o.get("trackId")
                .and_then(Value::as_str)
                .is_some_and(|id| track["id"] != id)
        {
            return Err(DbError::invalid_arg(
                "播放会话与数据库当前条目不一致，未导出",
            ));
        }
        o.insert("track".into(), track);
        o.insert("queue".into(), items.into());
        o.insert("queueIndex".into(), json!(idx));
    } else if !o.contains_key("track") {
        if let Some(id) = o
            .get("trackId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            let t = documents::hydrate(c, id)?;
            o.insert("track".into(), t);
        } else {
            return Ok(Value::Null);
        }
    }
    o.remove("trackId");
    o.remove("unselectedQueueId");
    o.retain(|_, v| !v.is_null());
    if let Some(m) = o.get_mut("playMode") {
        if *m == "repeat_one" || *m == "repeatOne" {
            *m = "repeat".into()
        } else if *m == "loop" {
            *m = "listLoop".into();
        }
    }
    Ok(v)
}
pub fn export(
    db: &TwilightDb,
    domains: &[String],
    files: &Map<String, Value>,
    created_at: &str,
) -> DbResult<Value> {
    let keys: BTreeSet<_> = domains.iter().cloned().collect();
    if keys.is_empty()
        || keys.len() != domains.len()
        || keys.iter().any(|k| !DOMAINS.contains(&k.as_str()))
    {
        return Err(DbError::invalid_arg("请选择有效的导出项目"));
    }
    let origin = if keys.contains("music") {
        initialize_origin(db)?
    } else {
        String::new()
    };
    let data = db.read(|c| {
        let tx = c.unchecked_transaction()?;
        if keys.contains("music") {
            music::Shadow::check_portable_direct_keys(&tx)?;
        }
        let v = rows(&tx, &keys, files, &origin)?;
        tx.commit()?;
        Ok(v)
    })?;
    codec::contract(
        "export",
        &json!({"format":"twilight-personal-data","version":2,"createdAt":created_at,"data":data}),
    )
}
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mapping {
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    pub domains: Vec<String>,
    pub conflict: String,
    pub mappings: Vec<Mapping>,
}
impl Options {
    pub fn initial(doc: &Value) -> Self {
        Self {
            domains: DOMAINS
                .iter()
                .filter(|k| doc["data"].get(**k).is_some())
                .map(|k| k.to_string())
                .collect(),
            conflict: "keep-local".into(),
            mappings: vec![],
        }
    }
    fn check(&self, backup: &Value) -> DbResult<BTreeSet<String>> {
        let domains = self.domains.iter().cloned().collect::<BTreeSet<_>>();
        let mut mappings = BTreeSet::new();
        if domains.is_empty()
            || domains.len() != self.domains.len()
            || domains
                .iter()
                .any(|d| !DOMAINS.contains(&d.as_str()) || backup["data"].get(d).is_none())
            || !matches!(self.conflict.as_str(), "keep-local" | "use-backup")
            || self.mappings.len() > 100
            || self.mappings.iter().any(|m| {
                m.from.trim().is_empty()
                    || m.to.trim().is_empty()
                    || m.from.encode_utf16().count() >= 4096
                    || m.to.encode_utf16().count() >= 4096
                    || m.from.contains('\0')
                    || m.to.contains('\0')
                    || !mappings.insert(&m.from)
            })
        {
            return Err(DbError::invalid_arg("恢复项目、冲突策略或路径映射无效"));
        }
        Ok(domains)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preview {
    pub view: Value,
    pub receipt: Option<String>,
    pub conflict: bool,
}
fn protected(backup: &Value, domains: &BTreeSet<String>) -> bool {
    backup["version"] == 2
        && ["music", "library", "playlists"]
            .iter()
            .any(|d| domains.contains(*d))
}
fn fence(c: &Connection, origin: &str) -> DbResult<String> {
    use sha2::{Digest, Sha256};
    // Native schemas do not share Electron's single revision owner. Also fence the
    // projected personal records: import, metadata and legacy writers may reuse revision numbers.
    let p = documents::playlists(c)?;
    let s = music::Shadow::current(c, origin, &p)?;
    let m = s.invoke("export", json!({"maxBytes":LIMIT}))?;
    let revisions = documents::list_rows(
        c,
        "SELECT scope,revision FROM browse_revisions WHERE scope IN ('library','catalog','metadata','identity','ratings','preferences','playlists','tags','focus','genres','exploration') ORDER BY scope",
    )?;
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, &(&p, &m, &revisions))?;
    Ok(format!("{:x}", digest.finalize()))
}
/// Confirm the viewed version at scheduling time, as well as inside the restart transaction.
pub fn check_receipt(
    db: &TwilightDb,
    doc: &Value,
    options: &Options,
    expected: Option<&str>,
) -> DbResult<()> {
    let keys = options.check(doc)?;
    if !protected(doc, &keys) {
        return Ok(());
    }
    let origin = initialize_origin(db)?;
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let actual = fence(&tx, &origin)?;
        tx.commit()?;
        if expected != Some(&actual) {
            return Err(DbError::invalid_arg(
                "音乐数据在预览后已变化，请更新预览再确认",
            ));
        }
        Ok(())
    })
}
pub fn preview(
    db: &TwilightDb,
    backup: &Value,
    files: &Map<String, Value>,
    options: &Options,
) -> DbResult<Preview> {
    codec::contract("validate", backup)?;
    if backup["data"].as_object().is_some_and(|d| d.is_empty()) && options.domains.is_empty() {
        let view = codec::contract(
            "preview",
            &json!({"backup":backup,"current":{},"options":options}),
        )?;
        return Ok(Preview {
            view,
            receipt: None,
            conflict: false,
        });
    }
    let keys = options.check(backup)?;
    let need = protected(backup, &keys);
    let origin = if need {
        initialize_origin(db)?
    } else {
        String::new()
    };
    db.read(|c|{
      let tx=c.unchecked_transaction()?;let mut current=rows(&tx,&keys,files,&origin)?;
      if backup["version"]==1&&keys.contains("playlists"){current.insert("playlists".into(),documents::playlists(&tx)?);}
      let mut view=codec::contract("preview",&json!({"backup":backup,"current":current,"options":options}))?;
      let mut conflict=false;
      if need{let scope=music::Shadow::current(&tx,&origin,&documents::playlists(&tx)?)?;let remap=codec::contract("restore",&json!({"backup":backup,"current":{},"options":options}))?;
        let music=scope.invoke("preview",json!({"music":remap.get("music"),"conflict":options.conflict}).as_object().map(|v|Value::Object(v.iter().filter(|(_,v)|!v.is_null()).map(|(k,v)|(k.clone(),v.clone())).collect())).unwrap())?;
        conflict=music["referenceConflicts"].as_array().is_some_and(|r|!r.is_empty())||music["dependencies"].as_array().is_some_and(|r|r.iter().any(|v|v=="music:identity-reference-conflict"));
        if let Some(r)=view["rows"].as_array_mut().and_then(|r|r.iter_mut().find(|r|r["domain"]=="music")) && keys.contains("music"){for k in ["incoming","current","conflicts"]{r[k]=music[k].clone()}}
        view["music"]=music;
      }
      let mut deps=vec![];if backup["version"]==2{for(domain,requires,reason) in [("music","library","仅在明确来源匹配后接回曲目"),("versions","library","未恢复的来源仍可能离线"),("music","versions","版本与首选音源由版本关系域恢复")] {
        if backup["data"].get(domain).is_some()&&(requires!="versions"||backup["data"].get("versions").is_some()){deps.push(json!({"domain":domain,"requires":requires,"selected":keys.contains(requires),"reason":reason}));}
      }}view["dependencies"]=deps.into();
      let receipt=if need{Some(fence(&tx,&origin)?)}else{None};tx.commit()?;Ok(Preview{view,receipt,conflict})
    })
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prepared {
    pub writes: Map<String, Value>,
}
/// Apply all SQLite owners in one transaction. The durable redo payload is committed
/// with them; a crash while publishing JSON owners only replays their confirmed writes.
pub fn apply(
    db: &TwilightDb,
    id: &str,
    backup: &Value,
    files: &Map<String, Value>,
    options: &Options,
    receipt: Option<&str>,
    authorized: &[String],
) -> DbResult<Prepared> {
    apply_checked(db, id, backup, files, options, receipt, authorized, Ok)
}
pub fn apply_checked(
    db: &TwilightDb,
    id: &str,
    backup: &Value,
    files: &Map<String, Value>,
    options: &Options,
    receipt: Option<&str>,
    authorized: &[String],
    prepare_files: impl FnOnce(Map<String, Value>) -> DbResult<Map<String, Value>> + Send,
) -> DbResult<Prepared> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(DbError::invalid_arg("恢复标识无效"));
    }
    codec::contract("validate", backup)?;
    let keys = options.check(backup)?;
    let need = protected(backup, &keys);
    let origin = if need {
        initialize_origin(db)?
    } else {
        String::new()
    };
    let cache = format!("backup:applied:{id}");
    let now = crate::library::now_epoch_ms();
    db.write(|tx| {
        if let Some(raw) = tx
            .query_row(
                "SELECT payload_json FROM app_kv_domains WHERE domain=?",
                [&cache],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(serde_json::from_str(&raw)?);
        }
        if need && receipt != Some(fence(tx, &origin)?.as_str()) {
            return Err(DbError::invalid_arg(
                "RESTORE_REVIEW: 音乐整理或曲库已变化，请重新预览备份",
            ));
        }
        let mut current = rows(tx, &keys, files, &origin)?;
        if backup["version"] == 1 && keys.contains("playlists") {
            current.insert("playlists".into(), documents::playlists(tx)?);
        }
        let mut merged = codec::contract(
            "restore",
            &json!({"backup":backup,"current":current,"options":options}),
        )?;
        let v = merged.as_object_mut().unwrap();
        let mut writes = Map::new();
        if let Some(doc) = v.remove("library") {
            let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
            let allowed = authorized
                .iter()
                .filter(|p| {
                    doc["folders"].as_array().is_some_and(|f| {
                        f.iter()
                            .any(|v| v.as_str().is_some_and(|s| norm(s) == norm(p)))
                    })
                })
                .cloned()
                .collect::<Vec<_>>();
            documents::save_library(tx, &doc, &allowed, now)?;
            if !allowed.is_empty() {
                writes.insert("authorizedLibraryFolders".into(), json!(allowed));
            }
        }
        if let Some(doc) = v.remove("playlists") {
            if backup["version"]==1{
                let mut lists=doc;let now_text=documents::stamp(tx,now)?;
                for p in lists.as_array_mut().unwrap(){
                    if !p["createdAt"].is_string(){p["createdAt"]=now_text.clone().into();}
                    if p["isDefault"]==true{
                        for id in p["trackIds"].as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_str){
                            if p["trackSnapshots"].get(id).is_none()&&crate::library::get_track_by_id_conn(tx,id)?.is_some(){
                                p["trackSnapshots"][id]=documents::hydrate(tx,id)?;
                            }
                        }
                    }
                }
                let existing=documents::playlists(tx)?;let origin=tx.query_row("SELECT json_extract(payload_json,'$') FROM app_kv_domains WHERE domain='backup:music-origin'",[],|r|r.get::<_,String>(0)).optional()?.unwrap_or_else(||uuid::Uuid::new_v4().to_string());
                let s=music::Shadow::current(tx,&origin,&existing)?;s.baseline()?;
                let result=s.invoke("restoreV1Playlists",json!({"id":id,"lists":lists,"now":now}))?;
                documents::save_playlists(tx,&result["data"],2,now)?;s.publish(tx,now)?;
            }else{documents::save_playlists(tx,&doc,2,now)?;}
        }
        if let Some(doc) = v.remove("music") {
            let s = music::Shadow::current(tx, &origin, &documents::playlists(tx)?)?;
            s.baseline()?;
            s.invoke(
                "apply",
                json!({"id":id,"music":doc,"conflict":options.conflict,"now":now}),
            )?;
            s.publish(tx, now)?;
        }
        for (k, doc) in v.iter() {
            match k.as_str() {
                "bookmarks" => documents::save_bookmarks(tx, doc, now)?,
                "queue" => documents::save_queue(tx, doc, now)?,
                "statistics" => documents::save_stats(tx, doc, now)?,
                "versions" => documents::save_versions(tx, doc, now)?,
                "playback" => {
                    writes.insert(k.clone(), install_playback(tx, doc)?);
                }
                "lyrics" | "radio" | "podcasts" => {
                    writes.insert(k.clone(), doc.clone());
                }
                _ => return Err(DbError::invalid_arg("未知恢复项目")),
            }
        }
        let p = Prepared {
            writes: prepare_files(writes)?,
        };
        documents::kv(tx, &cache, &serde_json::to_value(&p)?, now)?;
        Ok(p)
    })
}

/// Imports the SQLite-owned statistics and version relations selected in a personal backup.
/// The migration command uses this after its other domain writes so its report matches the
/// durable rows that were committed.
pub fn import_selected_domains(
    db: &TwilightDb,
    data: &Value,
    statistics: bool,
    versions: bool,
) -> DbResult<(usize, usize)> {
    let now = crate::library::now_epoch_ms();
    db.write(|tx| {
        let mut stats_count = 0;
        let mut versions_count = 0;
        if statistics {
            if let Some(doc) = data.get("statistics") {
                documents::save_stats(tx, doc, now)?;
                stats_count = doc.get("tracks").and_then(Value::as_object).map_or(0, |m| m.len());
            }
        }
        if versions {
            if let Some(doc) = data.get("versions") {
                documents::save_versions(tx, doc, now)?;
                versions_count = doc.pointer("/tracks/versions").and_then(Value::as_array).map_or(0, Vec::len)
                    + doc.pointer("/tracks/families").and_then(Value::as_array).map_or(0, Vec::len)
                    + doc.pointer("/albums/versions").and_then(Value::as_array).map_or(0, Vec::len)
                    + doc.pointer("/albums/families").and_then(Value::as_array).map_or(0, Vec::len);
            }
        }
        Ok((stats_count, versions_count))
    })
}
fn install_playback(tx: &Transaction<'_>, doc: &Value) -> DbResult<Value> {
    use crate::queue::{QueueInsertItem, QueuePlayMode as M, restore_queue_tx};
    if doc.is_null() {
        return Ok(Value::Null);
    }
    let mut out = doc.clone();
    let active = doc["track"]["id"]
        .as_str()
        .ok_or_else(|| DbError::invalid_arg("播放会话缺少曲目"))?;
    let one = vec![doc["track"].clone()];
    let queue = doc["queue"]
        .as_array()
        .filter(|q| !q.is_empty())
        .unwrap_or(&one);
    let index = doc.get("queueIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if queue.get(index).and_then(|v| v["id"].as_str()) != Some(active) {
        return Err(DbError::invalid_arg("会话曲目与队列位置不一致"));
    }
    let items = queue
        .iter()
        .map(|v| {
            Ok(QueueInsertItem {
                track_id: v["id"]
                    .as_str()
                    .ok_or_else(|| DbError::invalid_arg("队列条目缺少 ID"))?
                    .into(),
                snapshot_json: Some(v.to_string()),
            })
        })
        .collect::<DbResult<Vec<_>>>()?;
    let mode = match doc["playMode"].as_str() {
        Some("shuffle") => M::Shuffle,
        Some("listLoop") => M::Loop,
        Some("repeat") => M::RepeatOne,
        _ => M::Sequential,
    };
    let ids = queue
        .iter()
        .map(|v| {
            v["queueEntryId"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
        })
        .collect::<Vec<_>>();
    let s = restore_queue_tx(tx, &items, &ids, mode, index)?;
    let entry = s
        .selected_entry_id
        .ok_or_else(|| DbError::invalid_arg("恢复队列的位置无效"))?;
    if out.get("playMode").is_none() {
        out["playMode"] = "sequential".into()
    }
    out["trackId"] = active.into();
    out["libraryQueue"] = json!({"id":s.id,"revision":s.revision,"entryId":entry,"index":index});
    for k in ["track", "queue", "queueIndex", "queueRevision"] {
        out.as_object_mut().unwrap().remove(k);
    }
    Ok(out)
}
pub fn finish_files(db: &TwilightDb, id: &str) -> DbResult<()> {
    db.write(|tx| {
        tx.execute(
            "DELETE FROM app_kv_domains WHERE domain=?",
            [format!("backup:applied:{id}")],
        )?;
        Ok(())
    })
}

pub fn prepared(db: &TwilightDb, id: &str) -> DbResult<Option<Prepared>> {
    db.read(|c| {
        c.query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain=?",
            [format!("backup:applied:{id}")],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(|s| serde_json::from_str(&s).map_err(Into::into))
        .transpose()
    })
}

/// The same legacy owner verifies the exact description, snapshot, provider rights and revision.
/// Only the provenance receipt and its owning document revision are written to the live database.
pub fn provenance(db: &TwilightDb, id: &str, op: &str, args: Value) -> DbResult<Value> {
    if matches!(op, "provenance.list" | "provenance.read") {
        return db.read(|c| {
            let tx = c.unchecked_transaction()?;
            let (_, v) = music::Shadow::provenance(&tx, id, op, &args)?;
            tx.commit()?;
            Ok(v)
        });
    }
    if op != "provenance.review" {
        return Err(DbError::invalid_arg("未知出处操作"));
    }
    db.write(|tx|{
    let (s,result)=music::Shadow::provenance(tx,id,op,&args)?;
    let album=args["albumId"].as_str().unwrap_or("");let rev=args["snapshotRevision"].as_i64().unwrap_or(-2);
    let (raw,disposition):(String,String)=s.db.query_row("SELECT value,disposition FROM metadata_legacy_provenance WHERE plugin_id=? AND legacy_id=? AND snapshot_revision=? AND field='description'",rusqlite::params![id,album,rev],|r|Ok((r.get(0)?,r.get(1)?)))?;
    tx.execute("INSERT INTO metadata_legacy_provenance(plugin_id,legacy_id,snapshot_revision,field,value,disposition,origin) VALUES(?,?,?,'description',?,?,'review') ON CONFLICT(plugin_id,legacy_id,snapshot_revision,field) DO UPDATE SET value=excluded.value,disposition=excluded.disposition,origin=excluded.origin",rusqlite::params![id,album,rev,raw,disposition])?;
    tx.execute("UPDATE metadata_legacy_documents SET revision=revision+1 WHERE plugin_id=?",[id])?;
    crate::library::bump_browse_revision_tx(tx,"metadata",crate::library::now_epoch_ms())?;Ok(result)
  })
}
