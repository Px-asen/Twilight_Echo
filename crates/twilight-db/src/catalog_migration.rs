//! Source catalog observations and relations, with separate local revisions and import baselines.
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as SqlValue};
use serde_json::Value;
use std::collections::HashSet;

struct Table {
    name: &'static str,
    columns: &'static [&'static str],
    keys: usize,
}
impl Table {
    fn target(&self) -> &str {
        if self.name == "metadata_entities" {
            "identity_targets"
        } else {
            self.name
        }
    }
}
const TABLES: &[Table] = &[
    Table {
        name: "music_exploration_sets",
        columns: &[
            "id",
            "owner_id",
            "provider",
            "set_key",
            "revision",
            "truncated",
            "origin",
        ],
        keys: 1,
    },
    Table {
        name: "music_exploration_relations",
        columns: &[
            "id", "set_id", "from_id", "to_id", "kind", "position", "payload",
        ],
        keys: 1,
    },
    Table {
        name: "music_exploration_refs",
        columns: &["provider", "kind", "id_type", "value", "entity_id"],
        keys: 4,
    },
    Table {
        name: "catalog_entities",
        columns: &["id", "kind", "title", "artist", "identity"],
        keys: 1,
    },
    Table {
        name: "catalog_sources",
        columns: &[
            "id",
            "source_key",
            "provider",
            "track_id",
            "recording_id",
            "release_id",
            "album_key",
            "payload",
            "availability",
        ],
        keys: 1,
    },
    Table {
        name: "catalog_aliases",
        columns: &["namespace", "key", "entity_id"],
        keys: 2,
    },
    Table {
        name: "catalog_source_artists",
        columns: &["source_id", "artist_id"],
        keys: 2,
    },
    Table {
        name: "catalog_memberships",
        columns: &["owner", "source_id"],
        keys: 2,
    },
    Table {
        name: "catalog_facts",
        columns: &["source_id", "entity_id", "field", "value", "origin"],
        keys: 3,
    },
    Table {
        name: "catalog_release_projects",
        columns: &["release_id", "project_id"],
        keys: 1,
    },
    Table {
        name: "catalog_versions",
        columns: &[
            "scope",
            "id",
            "entity_id",
            "label",
            "preferred_source",
            "family_id",
            "preferred_version",
        ],
        keys: 2,
    },
    Table {
        name: "catalog_version_sources",
        columns: &["scope", "source_key", "version_id"],
        keys: 2,
    },
    Table {
        name: "catalog_state",
        columns: &["key", "value"],
        keys: 1,
    },
    Table {
        name: "catalog_imports",
        columns: &["id", "revision", "sequence"],
        keys: 1,
    },
    Table {
        name: "catalog_import_members",
        columns: &["import_id", "source_id"],
        keys: 2,
    },
    Table {
        name: "catalog_pending",
        columns: &["track_id"],
        keys: 1,
    },
    Table {
        name: "metadata_entities",
        columns: &["id", "provider", "kind", "external_id", "name"],
        keys: 1,
    },
    Table {
        name: "metadata_subjects",
        columns: &["id", "revision", "target_id", "mbid", "state"],
        keys: 1,
    },
    Table {
        name: "metadata_link_history",
        columns: &[
            "seq",
            "entity_id",
            "target_id",
            "mbid",
            "state",
            "evidence",
            "changed_at",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_facts",
        columns: &["target_id", "provider", "field", "language", "payload"],
        keys: 4,
    },
    Table {
        name: "metadata_overrides",
        columns: &["entity_id", "payload"],
        keys: 1,
    },
    Table {
        name: "metadata_jobs",
        columns: &[
            "id",
            "task_key",
            "entity_id",
            "state",
            "next_attempt",
            "input",
            "payload",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_demands",
        columns: &["job_id", "batch_id"],
        keys: 2,
    },
    Table {
        name: "metadata_identification_inputs",
        columns: &["entity_id", "revision"],
        keys: 1,
    },
    Table {
        name: "metadata_identity_refs",
        columns: &["provider", "kind", "id_type", "value", "target_id"],
        keys: 4,
    },
    Table {
        name: "metadata_identity_links",
        columns: &["id", "entity_id", "kind", "revision", "target_id", "state"],
        keys: 1,
    },
    Table {
        name: "metadata_identity_candidates",
        columns: &[
            "id",
            "entity_id",
            "kind",
            "candidate_key",
            "state",
            "revision",
            "payload",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_identity_suppressions",
        columns: &[
            "entity_id",
            "kind",
            "provider",
            "id_type",
            "value",
            "reason",
            "changed_at",
        ],
        keys: 5,
    },
    Table {
        name: "metadata_identity_history",
        columns: &[
            "seq",
            "link_id",
            "candidate_id",
            "state",
            "target_id",
            "evidence",
            "changed_at",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_identification_schedule",
        columns: &[
            "id",
            "entity_id",
            "origin",
            "demand_id",
            "dirty",
            "stamp",
            "configuration",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_identification_schedule_state",
        columns: &["key", "value"],
        keys: 1,
    },
    Table {
        name: "metadata_credit_sets",
        columns: &["target_id", "provider", "revision", "truncated"],
        keys: 2,
    },
    Table {
        name: "metadata_credits",
        columns: &["target_id", "provider", "position", "payload"],
        keys: 3,
    },
    Table {
        name: "metadata_source_preferences",
        columns: &["entity_id", "provider", "updated_at"],
        keys: 1,
    },
    Table {
        name: "metadata_artwork_overrides",
        columns: &["entity_id", "payload"],
        keys: 1,
    },
    Table {
        name: "metadata_legacy_documents",
        columns: &[
            "plugin_id",
            "state",
            "source_revision",
            "revision",
            "expected",
            "content_revision",
            "base",
            "input_revision",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_legacy_albums",
        columns: &["plugin_id", "legacy_id", "payload", "disposition"],
        keys: 2,
    },
    Table {
        name: "metadata_legacy_bindings",
        columns: &["plugin_id", "legacy_id", "entity_id", "evidence"],
        keys: 3,
    },
    Table {
        name: "metadata_legacy_history",
        columns: &["plugin_id", "revision", "payload", "bindings"],
        keys: 2,
    },
    Table {
        name: "metadata_legacy_inputs",
        columns: &["plugin_id", "legacy_id", "revision"],
        keys: 2,
    },
    Table {
        name: "metadata_legacy_batches",
        columns: &[
            "id",
            "plugin_id",
            "operation",
            "state",
            "expected",
            "document_revision",
            "created_at",
        ],
        keys: 1,
    },
    Table {
        name: "metadata_legacy_provenance",
        columns: &[
            "plugin_id",
            "legacy_id",
            "snapshot_revision",
            "field",
            "value",
            "disposition",
            "origin",
        ],
        keys: 4,
    },
];

fn values(row: &rusqlite::Row<'_>, count: usize) -> rusqlite::Result<Vec<Value>> {
    (0..count)
        .map(|index| {
            Ok(match row.get::<_, SqlValue>(index)? {
                SqlValue::Null => Value::Null,
                SqlValue::Integer(v) => v.into(),
                SqlValue::Real(v) => v.into(),
                SqlValue::Text(v) => v.into(),
                SqlValue::Blob(_) => {
                    return Err(rusqlite::Error::InvalidColumnType(
                        index,
                        index.to_string(),
                        rusqlite::types::Type::Blob,
                    ));
                }
            })
        })
        .collect()
}
fn sql_values(values: &[Value]) -> DbResult<Vec<SqlValue>> {
    values
        .iter()
        .map(|value| {
            Ok(match value {
                Value::Null => SqlValue::Null,
                Value::String(v) => SqlValue::Text(v.clone()),
                Value::Number(v) if v.is_i64() => SqlValue::Integer(v.as_i64().unwrap()),
                Value::Number(v) => SqlValue::Real(v.as_f64().unwrap()),
                _ => return Err(DbError::Sync("目录字段不是 SQLite 标量".into())),
            })
        })
        .collect()
}

/// The caller owns the read transaction. Only fixed schema identifiers enter SQL construction.
pub(crate) fn migrate(
    source: &Connection,
    db: &TwilightDb,
    origin: &str,
    now: i64,
    versions: Option<&crate::version_store::Incoming>,
    offline: Option<&crate::legacy_offline::OfflineCatalogReport>,
) -> DbResult<(usize, bool)> {
    let exists: bool = source.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='catalog_entities')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok((0, false));
    }
    let history = crate::metadata_history::Imported::read(source)?;
    let mut data = Vec::new();
    for table in TABLES {
        let mut schema = source.prepare(&format!("PRAGMA table_info({})", table.name))?;
        let columns = schema
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<HashSet<_>, _>>()?;
        if columns.is_empty() {
            continue;
        }
        let select = table
            .columns
            .iter()
            .map(|column| {
                if columns.contains(*column) {
                    Ok((*column).to_owned())
                } else if matches!(
                    *column,
                    "family_id"
                        | "preferred_version"
                        | "album_key"
                        | "release_id"
                        | "preferred_source"
                ) {
                    Ok("NULL".into())
                } else {
                    Err(DbError::Sync(format!(
                        "原版 {} 缺少 {}",
                        table.name, column
                    )))
                }
            })
            .collect::<DbResult<Vec<_>>>()?
            .join(",");
        let mut read = source.prepare(&format!("SELECT {select} FROM {}", table.name))?;
        let rows = read
            .query_map([], |r| values(r, table.columns.len()))?
            .collect::<Result<Vec<_>, _>>()?;
        data.push((table, rows));
    }
    db.write(|tx| {
        tx.execute("INSERT INTO identity_input_import_guard VALUES(1)",[])?;
        let mut changed=0;
        for (table,rows) in data {
            let names=table.columns.join(",");
            let keys=table.columns[..table.keys].join(",");
            let where_keys=table.columns[..table.keys].iter().enumerate().map(|(index,name)|format!("{name}=?{}",index+1)).collect::<Vec<_>>().join(" AND ");
            let marks=(1..=table.columns.len()).map(|n|format!("?{n}")).collect::<Vec<_>>().join(",");
            let updates=table.columns[table.keys..].iter().map(|name|format!("{name}=excluded.{name}")).collect::<Vec<_>>().join(",");
            let conflict=if updates.is_empty(){"DO NOTHING".into()}else{format!("DO UPDATE SET {updates}")};
            let mut read=tx.prepare(&format!("SELECT {names} FROM {} WHERE {where_keys}",table.target()))?;
            let mut write=tx.prepare(&format!("INSERT INTO {}({names}) VALUES({marks}) ON CONFLICT({keys}) {conflict}",table.target()))?;
            let mut seen=HashSet::new();
            for row in rows {
                if table.name=="catalog_sources" {
                    let occupying:Option<String>=tx.query_row("SELECT id FROM catalog_sources WHERE source_key=?1 AND id<>?2",params![row[1].as_str(),row[0].as_str()],|r|r.get(0)).optional()?;
                    if occupying.is_some(){return Err(DbError::Sync("此物理来源已由独立目录建立身份；原版目录未覆盖本地评分或歌单，请保留两份资料核对".into()));}
                }
                let key=serde_json::to_string(&row[..table.keys])?;
                if !seen.insert(key.clone()){return Err(DbError::Sync("原版目录主键重复".into()));}
                let current=read.query_row(params_from_iter(sql_values(&row[..table.keys])?),|r|values(r,table.columns.len())).optional()?;
                let baseline:Option<String>=tx.query_row("SELECT applied_json FROM catalog_import_rows WHERE source_root=?1 AND table_name=?2 AND row_key=?3",params![origin,table.name,key],|r|r.get(0)).optional()?;
                let previous:Option<Vec<Value>>=baseline.as_deref().map(serde_json::from_str).transpose()?;
                if previous.as_ref()==Some(&row) {continue;}
                if current.as_ref()!=Some(&row) && (previous.is_some() || current.is_some()) && current!=previous {
                    return Err(DbError::Sync(format!("{} 存在本地修改，目录导入未覆盖该版本",table.name)));
                }
                if current.as_ref()!=Some(&row) {write.execute(params_from_iter(sql_values(&row)?))?;changed+=1;}
                tx.execute("INSERT INTO catalog_import_rows VALUES(?1,?2,?3,?4) ON CONFLICT(source_root,table_name,row_key) DO UPDATE SET applied_json=excluded.applied_json",params![origin,table.name,key,serde_json::to_string(&row)?])?;
            }
            let old={let mut read=tx.prepare("SELECT row_key,applied_json FROM catalog_import_rows WHERE source_root=?1 AND table_name=?2")?;read.query_map(params![origin,table.name],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?};
            for (key,raw) in old {
                if seen.contains(&key){continue;}
                let old:Vec<Value>=serde_json::from_str(&raw)?;
                let current=read.query_row(params_from_iter(sql_values(&old[..table.keys])?),|r|values(r,table.columns.len())).optional()?;
                if current.is_some() && current.as_ref()!=Some(&old){return Err(DbError::Sync(format!("{} 的删除与本地修改冲突",table.name)));}
                if current.is_some(){tx.execute(&format!("DELETE FROM {} WHERE {where_keys}",table.target()),params_from_iter(sql_values(&old[..table.keys])?))?;changed+=1;}
                tx.execute("DELETE FROM catalog_import_rows WHERE source_root=?1 AND table_name=?2 AND row_key=?3",params![origin,table.name,key])?;
            }
        }
        // Correct the previous migration's album_project -> recording misclassification. The
        // original ID remains an album project even if its title was edited locally afterwards.
        tx.execute("INSERT INTO catalog_album_projects SELECT r.id,r.title,r.artist_credit,r.payload_json,r.updated_at FROM catalog_recordings r JOIN catalog_entities e ON e.id=r.id WHERE e.kind='album_project' AND json_extract(r.payload_json,'$.identity')=e.identity ON CONFLICT(id) DO NOTHING",[])?;
        tx.execute("DELETE FROM catalog_recordings WHERE id IN (SELECT id FROM catalog_album_projects) AND id IN (SELECT id FROM catalog_entities WHERE kind='album_project')",[])?;
        tx.execute("INSERT INTO catalog_album_projects SELECT id,title,artist,json_object('identity',identity),?1 FROM catalog_entities WHERE kind='album_project' ON CONFLICT(id) DO NOTHING",[now])?;
        if changed>0 {crate::library::bump_browse_revision_tx(tx,"catalog",now)?;}
        let imported=versions.map(|src|crate::version_store::import_tx(tx,src,now)).transpose()?.unwrap_or(false);
        if history.apply(tx,origin)? && changed == 0 {
            crate::library::bump_browse_revision_tx(tx,"catalog",now)?;
        }
        tx.execute("DELETE FROM identity_input_import_guard WHERE id=1",[])?;
        // A conflict rolls back both catalog changes and the transition away from live sync.
        if let Some(report)=offline { crate::legacy_offline::save_tx(tx,report)?; }
        Ok((changed,imported))
    })
}
