//! Sparse, per-origin baselines for direct profile import. The source cursor and the
//! bounded baseline cursor advance in primary-key order; unchanged records never
//! rewrite the library, and large evidence documents aren't collected into a Vec.
use super::*;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
type Key = [String; 3];
struct Table {
    name: &'static str,
    keys: &'static [&'static str],
    fields: &'static [&'static str],
}
const TABLES: &[Table] = &[
    Table {
        name: "music_genre_evidence",
        keys: &["target_kind", "target_id", "evidence_key"],
        fields: &["provider", "origin", "provenance", "raw", "values_json"],
    },
    Table {
        name: "music_genre_overrides",
        keys: &["target_kind", "target_id"],
        fields: &["genre_ids"],
    },
    Table {
        name: "music_genre_import_overrides",
        keys: &["target_kind", "target_id", "import_key"],
        fields: &["genre_ids"],
    },
    Table {
        name: "music_genre_import_nodes",
        keys: &["provider", "original_id"],
        fields: &["genre_id"],
    },
    Table {
        name: "music_genre_alias_bridges",
        keys: &["import_provider", "provider", "normalized"],
        fields: &["value", "genre_id", "ignored"],
    },
];
impl Table {
    fn transported(&self) -> bool {
        matches!(
            self.name,
            "music_genre_import_overrides"
                | "music_genre_import_nodes"
                | "music_genre_alias_bridges"
        )
    }
    fn arg_columns(&self, native: bool) -> String {
        self.keys
            .iter()
            .chain(self.fields.iter())
            .map(|col| {
                let expr = match (*col, native) {
                    ("raw", true) => "raw_json",
                    ("genre_ids", true) => "genre_ids_json",
                    _ => col,
                };
                format!("'{col}',{expr}")
            })
            .collect::<Vec<_>>()
            .join(",")
    }
    fn key(&self, row: &Value) -> DbResult<Key> {
        let mut key = Key::default();
        for (i, k) in self.keys.iter().enumerate() {
            key[i] = row[*k]
                .as_str()
                .ok_or_else(|| DbError::Sync(format!("{} 的标识字段不完整", self.name)))?
                .into();
        }
        Ok(key)
    }
    fn native(&self, tx: &Transaction<'_>, key: &Key) -> DbResult<Option<Value>> {
        let where_sql = self
            .keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k}=?{}", i + 1))
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = format!(
            "SELECT json_object({}) FROM {} WHERE {where_sql}",
            self.arg_columns(true),
            self.name
        );
        let raw: Option<String> = tx
            .prepare_cached(&sql)?
            .query_row(
                rusqlite::params_from_iter(key.iter().take(self.keys.len())),
                |r| r.get(0),
            )
            .optional()?;
        raw.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }
    fn write(
        &self,
        tx: &Transaction<'_>,
        key: &Key,
        row: Option<&Value>,
        now: i64,
    ) -> DbResult<()> {
        if let Some(v) = row {
            if self.name == "music_genre_evidence" {
                let _: Value = serde_json::from_str(
                    v["raw"]
                        .as_str()
                        .ok_or_else(|| DbError::Sync("缺少原始流派证据".into()))?,
                )?;
                crate::genre_store::evidence_values(v["values_json"].as_str().unwrap_or(""))?;
            } else if self.name == "music_genre_overrides" {
                let _: Vec<String> = serde_json::from_str(v["genre_ids"].as_str().unwrap_or(""))?;
            }
        }
        match (self.name, row) {
            ("music_genre_evidence", Some(r)) => {
                tx.execute("INSERT INTO music_genre_evidence(target_kind,target_id,evidence_key,provider,origin,provenance,raw_json,values_json) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(target_kind,target_id,evidence_key) DO UPDATE SET provider=excluded.provider,origin=excluded.origin,provenance=excluded.provenance,raw_json=excluded.raw_json,values_json=excluded.values_json",params![key[0],key[1],key[2],r["provider"].as_str(),r["origin"].as_str(),r["provenance"].as_str(),r["raw"].as_str(),r["values_json"].as_str()])?;
            }
            ("music_genre_overrides", Some(r)) => {
                tx.execute("INSERT INTO music_genre_overrides VALUES(?,?,?,?) ON CONFLICT(target_kind,target_id) DO UPDATE SET genre_ids_json=excluded.genre_ids_json,updated_at=excluded.updated_at",params![key[0],key[1],r["genre_ids"].as_str(),now])?;
            }
            ("music_genre_evidence", None) => {
                tx.execute("DELETE FROM music_genre_evidence WHERE target_kind=? AND target_id=? AND evidence_key=?",params![key[0],key[1],key[2]])?;
            }
            ("music_genre_overrides", None) => {
                tx.execute(
                    "DELETE FROM music_genre_overrides WHERE target_kind=? AND target_id=?",
                    params![key[0], key[1]],
                )?;
            }
            _ => unreachable!("only native tables reach this path"),
        }
        Ok(())
    }
}
struct Baselines<'a> {
    tx: &'a Transaction<'a>,
    domain: &'a str,
    table: &'a str,
    last: Option<Key>,
    page: VecDeque<(Key, String)>,
    done: bool,
}
impl Baselines<'_> {
    fn next(&mut self) -> DbResult<Option<(Key, String)>> {
        if self.page.is_empty() && !self.done {
            let query = if self.last.is_some() {
                "SELECT k1,k2,k3,original FROM legacy_genre_fact_baselines WHERE origin=?1 AND kind=?2 AND (k1,k2,k3)>(?3,?4,?5) ORDER BY k1,k2,k3 LIMIT 128"
            } else {
                "SELECT k1,k2,k3,original FROM legacy_genre_fact_baselines WHERE origin=?1 AND kind=?2 ORDER BY k1,k2,k3 LIMIT 128"
            };
            let mut st = self.tx.prepare_cached(query)?;
            let mut rows = match &self.last {
                Some(k) => st.query(params![self.domain, self.table, k[0], k[1], k[2]])?,
                None => st.query(params![self.domain, self.table])?,
            };
            while let Some(r) = rows.next()? {
                self.page
                    .push_back(([r.get(0)?, r.get(1)?, r.get(2)?], r.get(3)?));
            }
            self.done = self.page.len() < 128;
            self.last = self.page.back().map(|(k, _)| k.clone());
        }
        Ok(self.page.pop_front())
    }
}
/// Runs inside the same writer transaction as the nodes, edges and aliases.
pub(super) fn apply(
    tx: &Transaction<'_>,
    original: &Connection,
    origin: &str,
    now: i64,
) -> DbResult<bool> {
    let mut changed = false;
    let mut transport: Option<Value> = None;
    let mut transport_changed = false;
    for t in TABLES {
        if !table_exists(original, t.name)? {
            continue;
        } // Older schemas never owned this domain.
        tx.execute_batch("CREATE TABLE IF NOT EXISTS legacy_genre_fact_baselines(origin TEXT NOT NULL,kind TEXT NOT NULL,k1 TEXT NOT NULL,k2 TEXT NOT NULL,k3 TEXT NOT NULL,original TEXT NOT NULL,PRIMARY KEY(origin,kind,k1,k2,k3)) WITHOUT ROWID")?;
        let mut prior = Baselines {
            tx,
            domain: origin,
            table: t.name,
            last: None,
            page: VecDeque::new(),
            done: false,
        };
        let keys_sql = (0..3)
            .map(|i| t.keys.get(i).copied().unwrap_or("''"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT {keys_sql},json_object({}) FROM {} ORDER BY {}",
            t.arg_columns(false),
            t.name,
            t.keys.join(",")
        );
        let mut st = original.prepare_cached(&sql)?;
        let mut rows = st.query([])?;
        let mut source_next = || -> DbResult<Option<(Key, String)>> {
            Ok(if let Some(r) = rows.next()? {
                Some(([r.get(0)?, r.get(1)?, r.get(2)?], r.get(3)?))
            } else {
                None
            })
        };
        let mut s = source_next()?;
        let mut p = prior.next()?;
        let mut extra_map: Option<BTreeMap<Key, Value>> = None;
        let mut table_changed = false;
        while s.is_some() || p.is_some() {
            let key = match (&s, &p) {
                (Some((sk, _)), Some((pk, _))) => sk.min(pk).clone(),
                (Some((k, _)), None) | (None, Some((k, _))) => k.clone(),
                _ => unreachable!(),
            };
            let next = s
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.as_str());
            let previous = p
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.as_str());
            if next != previous {
                let incoming: Option<Value> = next.map(serde_json::from_str).transpose()?;
                let before: Option<Value> = previous.map(serde_json::from_str).transpose()?;
                let local = if t.transported() {
                    if transport.is_none() {
                        let raw:Option<String>=tx.query_row("SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",[],|r|r.get(0)).optional()?;
                        transport = Some(if let Some(raw) = raw {
                            serde_json::from_str(&raw)?
                        } else {
                            json!({})
                        });
                    }
                    if extra_map.is_none() {
                        let mut map = BTreeMap::new();
                        if let Some(rows) = transport.as_ref().unwrap()[t.name].as_array() {
                            for row in rows {
                                let k = t.key(row)?;
                                map.insert(k, row.clone());
                            }
                        }
                        extra_map = Some(map);
                    }
                    extra_map.as_ref().unwrap().get(&key).cloned()
                } else {
                    t.native(tx, &key)?
                };
                let desired = merge(
                    before.as_ref(),
                    local.as_ref(),
                    incoming.as_ref(),
                    &format!("{} · {}", t.name, key.join(" / ")),
                )?;
                if desired != local {
                    changed = true;
                    table_changed = true;
                    if let Some(map) = extra_map.as_mut() {
                        if let Some(r) = desired {
                            map.insert(key.clone(), r);
                        } else {
                            map.remove(&key);
                        }
                    } else {
                        t.write(tx, &key, desired.as_ref(), now)?;
                    }
                }
                if let Some(raw) = next {
                    tx.execute("INSERT INTO legacy_genre_fact_baselines VALUES(?,?,?,?,?,?) ON CONFLICT(origin,kind,k1,k2,k3) DO UPDATE SET original=excluded.original",params![origin,t.name,key[0],key[1],key[2],raw])?;
                } else {
                    tx.execute("DELETE FROM legacy_genre_fact_baselines WHERE origin=? AND kind=? AND k1=? AND k2=? AND k3=?",params![origin,t.name,key[0],key[1],key[2]])?;
                }
            }
            if next.is_some() {
                s = source_next()?
            }
            if previous.is_some() {
                p = prior.next()?
            }
        }
        if table_changed && let Some(map) = extra_map {
            transport.as_mut().unwrap()[t.name] = Value::Array(map.into_values().collect());
            transport_changed = true;
        }
    }
    if transport_changed {
        tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES('backup:music-transport',1,?1,?2) ON CONFLICT(domain) DO UPDATE SET revision=revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at",params![transport.unwrap().to_string(),now])?;
    }
    Ok(changed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_evidence_rows_overrides_and_import_receipts_merge_in_one_transaction() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("music-library.sqlite");
        let mut original = Connection::open(&path).unwrap();
        original.execute_batch(r#"
        CREATE TABLE music_genres(id TEXT PRIMARY KEY,name TEXT,name_en TEXT,parent_id TEXT,dictionary_version INTEGER,user_modified INTEGER);
        INSERT INTO music_genres VALUES('genre:rock','摇滚','Rock',NULL,1,0);
        CREATE TABLE music_genre_evidence(target_kind TEXT,target_id TEXT,evidence_key TEXT,provider TEXT,origin TEXT,provenance TEXT,raw TEXT,values_json TEXT,PRIMARY KEY(target_kind,target_id,evidence_key));
        CREATE TABLE music_genre_overrides(target_kind TEXT,target_id TEXT,genre_ids TEXT,PRIMARY KEY(target_kind,target_id));
        CREATE TABLE music_genre_import_nodes(provider TEXT,original_id TEXT,genre_id TEXT,PRIMARY KEY(provider,original_id));
        CREATE TABLE music_genre_import_overrides(target_kind TEXT,target_id TEXT,import_key TEXT,genre_ids TEXT,PRIMARY KEY(target_kind,target_id,import_key));
        CREATE TABLE music_genre_alias_bridges(import_provider TEXT,provider TEXT,normalized TEXT,value TEXT,genre_id TEXT,ignored INTEGER,PRIMARY KEY(import_provider,provider,normalized));
        INSERT INTO music_genre_overrides VALUES('collection','release','[]');
        INSERT INTO music_genre_import_nodes VALUES('collector','original','genre:rock');
        INSERT INTO music_genre_import_overrides VALUES('source','source:id','collector','["genre:rock"]');
        INSERT INTO music_genre_alias_bridges VALUES('collector','local','art rock','Art Rock','genre:rock',0);
        "#).unwrap();
        let values = r#"[{"value":"摇滚乐","normalized":"摇滚乐"}]"#;
        let raw = r#"{"format":"array","values":["摇滚乐"]}"#;
        {
            let tx = original.transaction().unwrap();
            for i in 0..270 {
                tx.execute("INSERT INTO music_genre_evidence VALUES('collection','release',?,'local','source','original',?,?)",params![format!("k{i:03}"),raw,values]).unwrap();
            }
            tx.commit().unwrap();
        }
        let db = TwilightDb::open_in_memory().unwrap();
        db.write(|tx|{tx.execute("INSERT INTO app_kv_domains VALUES('backup:music-transport',1,?,0)",[r#"{"meta":{"music_backup_origin":"mine"},"personal_preference_restores":[{"key":"keep"}]}"#])?;Ok(())}).unwrap();
        let sync = || -> DbResult<()> {
            let mut source = open_legacy_sqlite_readonly(&path)?;
            source.execute_batch("BEGIN")?;
            sync_legacy_genres(&mut source, &db, 100, &mut LegacySyncReport::default())?;
            source.execute_batch("COMMIT")?;
            Ok(())
        };
        sync().unwrap();
        sync().unwrap();
        let count = || {
            db.read(|c| {
                Ok(
                    c.query_row("SELECT count(*) FROM music_genre_evidence", [], |r| {
                        r.get::<_, usize>(0)
                    })?,
                )
            })
            .unwrap()
        };
        assert_eq!(count(), 270);
        let data = || {
            db.read(|c| {
                Ok(serde_json::from_str::<Value>(&c.query_row(
                    "SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",
                    [],
                    |r| r.get::<_, String>(0),
                )?)?)
            })
            .unwrap()
        };
        assert_eq!(
            data()["music_genre_import_nodes"][0]["original_id"],
            "original"
        );
        assert_eq!(
            data()["music_genre_import_overrides"][0]["target_id"],
            "source:id"
        );
        assert_eq!(
            data()["music_genre_alias_bridges"][0]["genre_id"],
            "genre:rock"
        );
        assert_eq!(data()["personal_preference_restores"][0]["key"], "keep");
        let (_, selection) =
            crate::genre_store::get_target_evidence(&db, "collection", "release").unwrap();
        assert!(selection.overridden && selection.genre_ids.is_empty());
        original.execute_batch("DELETE FROM music_genre_overrides; DELETE FROM music_genre_evidence WHERE evidence_key BETWEEN 'k125' AND 'k130'; UPDATE music_genre_evidence SET provenance='upstream' WHERE evidence_key='k143'; DELETE FROM music_genre_import_nodes;").unwrap();
        db.write(|tx|{tx.execute("UPDATE music_genre_evidence SET provenance='local change' WHERE evidence_key='k220'",[])?;Ok(())}).unwrap();
        sync().unwrap();
        assert_eq!(count(), 264);
        assert_eq!(data()["music_genre_import_nodes"], json!([]));
        let (_, selection) =
            crate::genre_store::get_target_evidence(&db, "collection", "release").unwrap();
        assert!(!selection.overridden);
        assert_eq!(selection.genre_ids, ["genre:rock"]);
        let get = |key: &str| {
            db.read(|c| {
                Ok(c.query_row(
                    "SELECT provenance FROM music_genre_evidence WHERE evidence_key=?",
                    [key],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap()
        };
        assert_eq!(get("k220"), "local change");
        assert_eq!(get("k143"), "upstream");
        original.execute_batch("UPDATE music_genre_evidence SET provenance='other' WHERE evidence_key='k220'; UPDATE music_genre_evidence SET provenance='should rollback' WHERE evidence_key='k001';").unwrap();
        assert!(matches!(sync(), Err(DbError::Sync(_))));
        assert_eq!(get("k001"), "original");
        original.execute_batch("UPDATE music_genre_evidence SET provenance='local change' WHERE evidence_key='k220'").unwrap();
        sync().unwrap();
        assert_eq!(get("k001"), "should rollback");
        assert_eq!(data()["meta"]["music_backup_origin"], "mine");
    }
}
