//! Confirming an edit updates both the durable graph and its catalog bindings in one transaction.
//! File, playlist, queue and physical-release IDs are never rewritten.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, now_epoch_ms},
    version_rules::{Graph, Operation, Scope},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
const DOMAIN: &str = "core:versions";
type Rows = Map<String, Value>;
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub revision: i64,
    raw: Option<Arc<str>>,
    pub graph: Arc<Graph>,
}
#[derive(Clone, Debug)]
pub struct Preview {
    base: Snapshot,
    after: Arc<Graph>,
}
impl Preview {
    pub fn before(&self) -> &Graph {
        &self.base.graph
    }
    pub fn after(&self) -> &Graph {
        &self.after
    }
}
fn stored(c: &Connection) -> DbResult<(i64, Option<Arc<str>>)> {
    Ok(c.query_row(
        "SELECT revision,payload_json FROM app_kv_domains WHERE domain=?",
        [DOMAIN],
        |r| Ok((r.get(0)?, Some(Arc::from(r.get::<_, String>(1)?)))),
    )
    .optional()?
    .unwrap_or((0, None)))
}
fn decode(revision: i64, raw: Option<Arc<str>>) -> DbResult<Snapshot> {
    let mut g = Graph::from_rows(raw.as_deref().unwrap_or("{}"))?;
    // A new Core session enumerates persisted rows in BINARY key order. In an existing
    // session edits retain insertion order, which decides which family survives a merge.
    for d in [&mut g.tracks, &mut g.albums] {
        d.versions.sort_by(|a, b| a.id.cmp(&b.id));
        d.families.sort_by(|a, b| a.id.cmp(&b.id));
    }
    let graph = Arc::new(g);
    Ok(Snapshot {
        revision,
        raw,
        graph,
    })
}
pub(crate) fn read_conn(c: &Connection, db: &TwilightDb) -> DbResult<Snapshot> {
    let (revision, raw) = stored(c)?;
    let mut cache = db.version_session.lock();
    if let Some(s) = cache
        .as_ref()
        .filter(|s| s.revision == revision && s.raw == raw)
    {
        return Ok(s.clone());
    }
    let s = decode(revision, raw)?;
    // A reader may be finishing an older WAL snapshot after a new graph was published.
    if cache.as_ref().is_none_or(|old| old.revision <= revision) {
        *cache = Some(s.clone());
    }
    Ok(s)
}
pub(crate) fn fence(c: &Connection, s: &Snapshot) -> DbResult<()> {
    let (rev, raw) = stored(c)?;
    if rev != s.revision || raw != s.raw {
        return Err(DbError::invalid_arg("版本记录已变化，请重新读取"));
    }
    Ok(())
}
/// Only look up displayed rows. Absent keys have no manual version decision and retain
/// their imported provider preference in the source picker.
pub fn displayed_track_preferences(db: &TwilightDb, keys: &[String]) -> DbResult<HashMap<String,bool>> {
    let keys = serde_json::to_string(keys)?;
    db.read(|conn| {
        let mut stmt = conn.prepare_cached("SELECT s.source_key, v.preferred_source IS s.source_key
            FROM json_each(?1) k JOIN catalog_version_sources s ON s.scope='tracks' AND s.source_key=k.value
            JOIN catalog_versions v ON v.scope=s.scope AND v.id=s.version_id")?;
        Ok(stmt.query_map([keys], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<Result<_,_>>()?)
    })
}

pub fn read(db: &TwilightDb) -> DbResult<Snapshot> {
    db.read(|c| read_conn(c, db))
}
pub fn preview(
    base: &Snapshot,
    scope: Scope,
    op: Operation,
    keys: &[String],
    label: &str,
) -> DbResult<Preview> {
    let after = base
        .graph
        .preview(scope, op, keys, label, || uuid::Uuid::new_v4().to_string())?;
    Ok(Preview {
        base: base.clone(),
        after: Arc::new(after),
    })
}
fn encoded(before: Option<&str>, after: &Graph) -> DbResult<String> {
    let mut r: Rows = serde_json::from_str(before.unwrap_or("{}"))?;
    for (scope, d) in [("tracks", &after.tracks), ("albums", &after.albums)] {
        let vs = format!("{scope}:versions:");
        let fs = format!("{scope}:families:");
        r.retain(|k, _| !k.starts_with(&vs) && !k.starts_with(&fs));
        for v in &d.versions {
            r.insert(format!("{vs}{}", v.id), serde_json::to_value(v)?);
        }
        for f in &d.families {
            r.insert(format!("{fs}{}", f.id), serde_json::to_value(f)?);
        }
    }
    Ok(serde_json::to_string(&r)?)
}
fn save(tx: &Transaction<'_>, revision: i64, raw: &str, now: i64) -> DbResult<()> {
    tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(domain) DO UPDATE SET revision=excluded.revision,payload_json=excluded.payload_json,updated_at=excluded.updated_at",params![DOMAIN,revision,raw,now])?;
    Ok(())
}
pub fn confirm(db: &TwilightDb, draft: &Preview) -> DbResult<i64> {
    db.write_raw(|conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (rev, raw) = stored(&tx)?;
        if rev != draft.base.revision || raw != draft.base.raw {
            return Err(DbError::invalid_arg("版本记录已变化，请重新预览"));
        }
        let next_rev = rev
            .checked_add(1)
            .ok_or_else(|| DbError::invalid_arg("版本修订号溢出"))?;
        let now = now_epoch_ms();
        let next = encoded(raw.as_deref(), &draft.after)?;
        project(&tx, &draft.base.graph, &draft.after)?;
        save(&tx, next_rev, &next, now)?;
        bump_browse_revision_tx(&tx, "catalog", now)?;
        // Readers of in-memory profiles run on the writer too. Never hold the cache
        // while waiting for that writer; publish the live ordering only after commit.
        let mut cache = db.version_session.lock();
        tx.commit()?;
        *cache = Some(Snapshot {
            revision: next_rev,
            raw: Some(Arc::from(next)),
            graph: draft.after.clone(),
        });
        Ok(next_rev)
    })
}

// Only replace bindings owned by the version documents being reconciled. A catalog imported
// without its core-state file may still contain manual relationships that cannot be reconstructed.
pub(crate) fn project(tx: &Transaction<'_>, old: &Graph, new: &Graph) -> DbResult<()> {
    for (scope, kind, old, d) in [
        ("tracks", "recording", &old.tracks, &new.tracks),
        ("albums", "release", &old.albums, &new.albums),
    ] {
        if old == d {
            continue;
        }
        let ids = old
            .versions
            .iter()
            .chain(d.versions.iter())
            .map(|v| v.id.as_str())
            .collect::<HashSet<_>>();
        let owned = serde_json::to_string(&ids)?;
        let existing_entities:HashMap<String,String>=tx.prepare_cached("SELECT id,entity_id FROM catalog_versions WHERE scope=? AND id IN(SELECT value FROM json_each(?))")?.query_map(params![scope,owned],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<Result<_,_>>()?;
        let mut bindings=tx.prepare_cached("SELECT s.source_key,v.entity_id FROM catalog_version_sources s JOIN catalog_versions v ON v.scope=s.scope AND v.id=s.version_id WHERE s.scope=? AND s.version_id IN(SELECT value FROM json_each(?))")?;
        let before: HashMap<String, String> = bindings
            .query_map(params![scope, owned], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        tx.execute("DELETE FROM catalog_version_sources WHERE scope=? AND version_id IN(SELECT value FROM json_each(?))",params![scope,owned])?;
        tx.execute(
            "DELETE FROM catalog_versions WHERE scope=? AND id IN(SELECT value FROM json_each(?))",
            params![scope, owned],
        )?;
        let families: HashMap<_, _> = d
            .families
            .iter()
            .flat_map(|f| f.versions.iter().map(move |id| (id, f)))
            .collect();
        let mut after = HashMap::new();
        let mut insert = tx.prepare_cached(
            "INSERT INTO catalog_version_sources(scope,source_key,version_id) VALUES(?,?,?)",
        )?;
        let mut version=tx.prepare_cached("INSERT INTO catalog_versions(scope,id,entity_id,label,preferred_source,family_id,preferred_version) VALUES(?,?,?,?,?,?,?)")?;
        for v in &d.versions {
            let key = json!([scope, v.id]).to_string();
            let existing:Option<String>=tx.query_row("SELECT entity_id FROM catalog_aliases WHERE namespace='manual.version' AND key=?",[&key],|r|r.get(0)).optional()?;
            let retained = existing_entities.get(&v.id);
            if existing.as_ref().zip(retained).is_some_and(|(a, b)| a != b) {
                return Err(DbError::Sync("人工版本的别名与原有实体冲突".into()));
            }
            let needs_alias = existing.is_none() && retained.is_some();
            let eid = if let Some(id) = existing.or_else(|| retained.cloned()) {
                if needs_alias {
                    tx.execute(
                        "INSERT INTO catalog_aliases VALUES('manual.version',?,?)",
                        params![key, id],
                    )?;
                }
                if tx.execute("UPDATE catalog_entities SET title=?1,artist='' WHERE id=?2 AND kind=?3 AND identity='manual'",params![v.label,id,kind])?!=1{return Err(DbError::Sync("原有人工版本实体损坏".into()))}
                id
            } else {
                let id = format!("music_{}", uuid::Uuid::new_v4());
                tx.execute(
                    "INSERT INTO catalog_entities VALUES(?1,?2,?3,'','manual')",
                    params![id, kind, v.label],
                )?;
                tx.execute(
                    "INSERT INTO catalog_aliases VALUES('manual.version',?1,?2)",
                    params![key, id],
                )?;
                id
            };
            if kind == "release" {
                crate::local_catalog::version_project(tx, &eid, &v.label)?;
            }
            let f = families.get(&v.id);
            version.execute(params![
                scope,
                v.id,
                eid,
                v.label,
                v.preferred_source,
                f.map(|f| &f.id),
                f.and_then(|f| f.preferred_version.as_ref())
            ])?;
            for s in &v.sources {
                insert.execute(params![scope, s, v.id])?;
                after.insert(s.clone(), eid.clone());
            }
        }
        let mut changed = HashSet::new();
        let mut entities = HashSet::new();
        for key in before.keys().chain(after.keys()) {
            if before.get(key) != after.get(key) && changed.insert(key) {
                entities.extend(before.get(key));
                entities.extend(after.get(key));
            }
        }
        if !changed.is_empty() {
            let (key, physical) = if scope == "tracks" {
                ("source_key", "recording_id")
            } else {
                ("album_key", "release_id")
            };
            let sql = format!(
                "WITH touched(id) AS (SELECT value FROM json_each(?1) UNION SELECT {physical} FROM catalog_sources WHERE {physical} IS NOT NULL AND {key} IN(SELECT value FROM json_each(?2))), expanded(id) AS(SELECT id FROM touched UNION SELECT project_id FROM catalog_release_projects WHERE release_id IN(SELECT id FROM touched)) INSERT INTO metadata_identification_inputs(entity_id,revision) SELECT id,1 FROM expanded WHERE 1 ON CONFLICT(entity_id) DO UPDATE SET revision=revision+1"
            );
            tx.execute(
                &sql,
                params![
                    serde_json::to_string(&entities)?,
                    serde_json::to_string(&changed)?
                ],
            )?;
        }
    }
    Ok(())
}

/// Read from a single source core_state transaction before reconciling its companion library
/// catalog. Importing both into one destination transaction protects a native preview from
/// observing a new projection paired with an old graph.
pub(crate) struct Incoming {
    pub origin: String,
    pub revision: i64,
    pub rows: Rows,
}
pub(crate) fn import_tx(tx: &Transaction<'_>, src: &Incoming, now: i64) -> DbResult<bool> {
    let baseline:Option<(String,i64,String)>=tx.query_row("SELECT origin,revision,payload_json FROM version_import_baselines WHERE origin IN(?1,'') ORDER BY (origin=?1) DESC LIMIT 1",[&src.origin],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let base: Rows = baseline
        .as_ref()
        .map(|v| serde_json::from_str(&v.2))
        .transpose()?
        .unwrap_or_default();
    if baseline
        .as_ref()
        .is_some_and(|(origin, revision, _)| origin == &src.origin && *revision == src.revision)
        && base == src.rows
    {
        return Ok(false);
    }
    let (revision, raw) = stored(tx)?;
    let current = decode(revision, raw)?;
    let mut merged: Rows = serde_json::from_str(current.raw.as_deref().unwrap_or("{}"))?;
    let mut changed = false;
    for key in src
        .rows
        .keys()
        .chain(base.keys().filter(|k| !src.rows.contains_key(*k)))
    {
        let (old, incoming, ours) = (base.get(key), src.rows.get(key), merged.get(key));
        if old == incoming || ours == incoming {
            continue;
        }
        if ours != old {
            return Err(DbError::Sync(format!(
                "版本记录 {key} 在两份资料中均已修改，请核对后重新导入"
            )));
        }
        if let Some(v) = incoming {
            merged.insert(key.clone(), v.clone());
        } else {
            merged.shift_remove(key);
        }
        changed = true;
    }
    let revision = if changed {
        src.revision.max(
            current
                .revision
                .checked_add(1)
                .ok_or_else(|| DbError::invalid_arg("版本修订号溢出"))?,
        )
    } else {
        src.revision.max(current.revision)
    };
    if changed || current.raw.is_none() || revision != current.revision {
        let raw = serde_json::to_string(&merged)?;
        let graph = Graph::from_rows(&raw)?;
        project(tx, &current.graph, &graph)?;
        save(tx, revision, &raw, now)?;
        if changed {
            bump_browse_revision_tx(tx, "catalog", now)?;
        }
    }
    tx.execute("INSERT INTO version_import_baselines VALUES(?1,?2,?3) ON CONFLICT(origin) DO UPDATE SET revision=excluded.revision,payload_json=excluded.payload_json",params![src.origin,src.revision,serde_json::to_string(&src.rows)?])?;
    if baseline
        .as_ref()
        .is_some_and(|(origin, _, _)| origin.is_empty())
    {
        tx.execute("DELETE FROM version_import_baselines WHERE origin=''", [])?;
    }
    Ok(true)
}
