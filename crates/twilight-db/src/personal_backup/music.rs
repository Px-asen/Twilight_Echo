use super::documents::{stamp, val};
use crate::{DbError, DbResult};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as Sql};
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, rc::Rc};

// This database exists only inside one native export/preview/restore. The SQL owner cannot
// access the library connection; portable input is always supplied as values, never SQL.
pub(super) struct Shadow {
    pub db: Rc<Connection>,
    ctx: Context,
    _vm: Runtime,
}
impl Shadow {
    fn empty() -> DbResult<Self> {
        let c = Rc::new(Connection::open_in_memory()?);
        c.execute_batch(include_str!("../../assets/personal-schema.sql"))?;
        let vm = Runtime::new().map_err(DbError::invalid_arg)?;
        vm.set_memory_limit(2 * 1024 * 1024 * 1024);
        vm.set_max_stack_size(4 * 1024 * 1024);
        let ctx = Context::full(&vm).map_err(DbError::invalid_arg)?;
        let conn = c.clone();
        ctx.with(|x| {
            x.globals().set(
                "__backupUuid",
                Function::new(x.clone(), || uuid::Uuid::new_v4().to_string())?,
            )?;
            x.globals().set(
                "__backupSql",
                Function::new(
                    x.clone(),
                    move |mode: String, sql: String, args: String| -> String {
                        (if mode == "exec" {
                            conn.execute_batch(&sql)
                                .map(|_| Value::Null)
                                .map_err(Into::into)
                        } else {
                            crate::metadata_work::sql(&conn, &mode, &sql, &args)
                        })
                        .unwrap_or_else(|e| json!({"error":e.to_string()}))
                        .to_string()
                    },
                )?,
            )?;
            x.eval::<(), _>(include_str!("../../assets/personal-music.js"))
        })
        .map_err(DbError::invalid_arg)?;
        Ok(Self {
            db: c,
            ctx,
            _vm: vm,
        })
    }
    pub(super) fn invoke(&self, op: &str, data: Value) -> DbResult<Value> {
        self.ctx.with(|ctx| {
            let f: Function = ctx
                .globals()
                .get("nativeMusicBackup")
                .map_err(DbError::invalid_arg)?;
            let raw: String = f
                .call((op, data.to_string()))
                .catch(&ctx)
                .map_err(|e| DbError::invalid_arg(e.to_string()))?;
            val(&raw)
        })
    }
    pub(super) fn provenance(
        c: &Connection,
        id: &str,
        op: &str,
        args: &Value,
    ) -> DbResult<(Self, Value)> {
        let s = Self::empty()?;
        s.db.execute_batch("PRAGMA foreign_keys=OFF;BEGIN")?;
        for t in [
            "metadata_legacy_documents",
            "metadata_legacy_albums",
            "metadata_legacy_history",
            "metadata_legacy_provenance",
        ] {
            let fields = cols(&s.db, t)?
                .into_iter()
                .filter(|k| cols(c, t).is_ok_and(|v| v.contains(k)))
                .map(|k| quote(&k))
                .collect::<Vec<_>>()
                .join(",");
            let query = format!("SELECT {fields} FROM {} WHERE plugin_id=?", quote(t));
            let mut st = c.prepare(&query)?;
            let n = st.column_count();
            let mut out = s.db.prepare(&format!(
                "INSERT INTO {} ({fields}) VALUES({})",
                quote(t),
                vec!["?"; n].join(",")
            ))?;
            let mut rows = st.query([id])?;
            while let Some(r) = rows.next()? {
                let data = (0..n)
                    .map(|i| r.get::<_, Sql>(i))
                    .collect::<Result<Vec<_>, _>>()?;
                out.execute(params_from_iter(data))?;
            }
        }
        s.db.execute_batch("COMMIT")?;
        let v = s.invoke(op, json!({"id":id,"args":args}))?;
        Ok((s, v))
    }
    pub(super) fn check_portable_direct_keys(c: &Connection) -> DbResult<()> {
        // A track-scoped GPUI value has a portable counterpart only after catalog identity
        // resolution. Refuse silent omission for a not-yet-indexed or ambiguous local track.
        for (table, other) in [
            ("personal_rating_values", "steps"),
            ("personal_preference_values", "state"),
            ("personal_tag_assignments", "tag_id"),
        ] {
            let mut st=c.prepare(&format!("SELECT target_key,{other} FROM {table} WHERE json_extract(target_key,'$[1]')='track'"))?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let key: Vec<String> = serde_json::from_str(&r.get::<_, String>(0)?)?;
                let id = key
                    .get(2)
                    .ok_or_else(|| DbError::invalid_arg("本机曲目身份无效"))?;
                let rec:Option<String>=c.query_row("SELECT min(s.recording_id) FROM catalog_sources s JOIN tracks t ON t.id=s.track_id AND t.source=s.provider WHERE t.id=? HAVING count(distinct s.recording_id)=1 AND min(s.recording_id)<>''",[id],|r|r.get(0)).optional()?;
                let Some(rec) = rec else {
                    return Err(DbError::invalid_arg(format!(
                        "曲目 {id} 尚未建立唯一目录身份；请完成索引或取消勾选音乐整理后导出"
                    )));
                };
                let canonical = crate::personal_target::resolve(c, &rec, "recording")?.key;
                let has: bool = if table == "personal_tag_assignments" {
                    c.query_row("SELECT EXISTS(SELECT 1 FROM personal_tag_assignments WHERE target_key=? AND tag_id=?)",params![canonical,r.get::<_,String>(1)?],|r|r.get(0))?
                } else {
                    c.query_row(
                        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE target_key=?)"),
                        [canonical],
                        |r| r.get(0),
                    )?
                };
                if !has {
                    return Err(DbError::invalid_arg(format!(
                        "曲目 {id} 的本机整理尚未绑定到录音；请完成目录整理或先导出其他项目"
                    )));
                }
            }
        }
        if c.query_row("SELECT EXISTS(SELECT 1 FROM music_genre_edges GROUP BY child_genre_id HAVING COUNT(*)>1)",[],|r|r.get::<_,bool>(0))?{return Err(DbError::invalid_arg("流派含多个父级，原版备份格式不能无损表示；请先整理层级或单独导出其他项目"))}
        Ok(())
    }
    pub(super) fn current(c: &Connection, origin: &str, playlists: &Value) -> DbResult<Self> {
        let s = Self::empty()?;
        let dst = &s.db;
        dst.execute_batch("PRAGMA foreign_keys=OFF;BEGIN")?;
        for (table, native) in EQUALS {
            copy_common(c, dst, native, table)?;
        }
        for (to, query) in PROJECT {
            copy(c, dst, to, query)?;
        }
        let extra: Option<String> = c
            .query_row(
                "SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(raw) = extra {
            let data = val(&raw)?;
            for t in TRANSFER_ONLY {
                if let Some(rows) = data[t].as_array() {
                    for row in rows {
                        insert_json(dst, t, row)?;
                    }
                }
            }
            if let Some(meta) = data["meta"].as_object() {
                for (k, v) in meta {
                    if k.starts_with("music_backup_") {
                        dst.execute(
                            "INSERT OR REPLACE INTO meta VALUES(?,?)",
                            params![k, v.as_str()],
                        )?;
                    }
                }
            }
        }
        dst.execute(
            "INSERT OR REPLACE INTO meta VALUES('music_backup_origin',?)",
            [origin],
        )?;
        if let Some(p) = playlists
            .as_array()
            .and_then(|p| p.iter().find(|p| p["isDefault"] == true))
        {
            let rev = crate::library::get_browse_revision_conn(c, "playlists")?;
            dst.execute("INSERT INTO personal_preference_playlists(id,revision,saved_at,payload,legacy_revision,default_id,migration_receipt) VALUES(1,?1,?2,?3,0,?4,'{}')",params![rev,stamp(c,0)?,playlists.to_string(),p["id"].as_str()])?;
        }
        copy(
            c,
            dst,
            "catalog_state",
            "SELECT key,value FROM catalog_state WHERE key LIKE 'membership_added:%'",
        )?;
        dst.execute_batch("COMMIT;PRAGMA foreign_keys=ON")?;
        Ok(s)
    }
}
pub(super) const EQUALS: &[(&str, &str)] = &[
    ("catalog_entities", "catalog_entities"),
    ("catalog_sources", "catalog_sources"),
    ("catalog_aliases", "catalog_aliases"),
    ("metadata_entities", "identity_targets"),
    ("metadata_identity_refs", "metadata_identity_refs"),
    ("music_exploration_refs", "music_exploration_refs"),
    ("metadata_subjects", "metadata_subjects"),
    ("metadata_identity_links", "metadata_identity_links"),
    (
        "metadata_identity_suppressions",
        "metadata_identity_suppressions",
    ),
    ("metadata_identity_history", "metadata_identity_history"),
    ("metadata_link_history", "metadata_link_history"),
    ("metadata_overrides", "metadata_overrides"),
    ("metadata_source_preferences", "metadata_source_preferences"),
    ("metadata_artwork_overrides", "metadata_artwork_overrides"),
    ("music_exploration_sets", "music_exploration_sets"),
    ("music_exploration_relations", "music_exploration_relations"),
    ("metadata_legacy_documents", "metadata_legacy_documents"),
    ("metadata_legacy_albums", "metadata_legacy_albums"),
    ("metadata_legacy_inputs", "metadata_legacy_inputs"),
    ("metadata_legacy_history", "metadata_legacy_history"),
    ("metadata_legacy_bindings", "metadata_legacy_bindings"),
    ("metadata_legacy_provenance", "metadata_legacy_provenance"),
];
pub(super) const TRANSFER_ONLY: &[&str] = &[
    "personal_preference_restores",
    "music_genre_import_overrides",
    "music_genre_import_nodes",
    "music_genre_alias_bridges",
];
const PROJECT: &[(&str, &str)] = &[
    (
        "personal_rating_values",
        "SELECT 'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,steps,revision,updated_at FROM personal_rating_values WHERE json_extract(target_key,'$[1]') IN ('recording','release')",
    ),
    (
        "personal_rating_history",
        "SELECT id seq,'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,steps,revision,changed_at updated_at,reason FROM personal_rating_history WHERE json_extract(target_key,'$[1]') IN ('recording','release')",
    ),
    (
        "personal_preference_values",
        "SELECT 'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,state,revision,updated_at FROM personal_preference_values WHERE json_extract(target_key,'$[1]')<>'track'",
    ),
    (
        "personal_preference_history",
        "SELECT id seq,'default' profile_id,target_key,json_extract(target_key,'$[1]') kind,state,revision,changed_at updated_at,reason FROM personal_preference_history WHERE json_extract(target_key,'$[1]')<>'track'",
    ),
    (
        "personal_tags",
        "SELECT 'default' profile_id,id,display_name name,normalized_name,name_revision,members_revision,updated_at FROM personal_tags",
    ),
    (
        "personal_tag_members",
        "SELECT 'default' profile_id,tag_id,json_extract(target_key,'$[2]') entity_id FROM personal_tag_assignments WHERE json_extract(target_key,'$[1]')<>'track'",
    ),
    (
        "personal_focus_queries",
        "SELECT 'default' profile_id,id,name,normalized_name,ast_json AS query,name_revision,query_revision,updated_at FROM personal_focus_presets",
    ),
    (
        "music_genres",
        "SELECT g.id,g.name,g.name_en,(SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id=g.id) parent_id,dictionary_version,user_modified FROM music_genres g",
    ),
    (
        "music_genre_aliases",
        "SELECT provider,normalized,raw_value AS value,genre_id,ignored,normalization_version,user_modified FROM music_genre_scoped_aliases",
    ),
    (
        "music_genre_overrides",
        "SELECT target_kind,target_id,genre_ids_json genre_ids FROM music_genre_overrides",
    ),
];
fn cols(c: &Connection, t: &str) -> DbResult<Vec<String>> {
    let mut st = c.prepare("SELECT name FROM pragma_table_info(?) ORDER BY cid")?;
    Ok(st.query_map([t], |r| r.get(0))?.collect::<Result<_, _>>()?)
}
fn quote(id: &str) -> String {
    format!("\"{}\"", id.replace('"', "\"\""))
}
fn copy_common(from: &Connection, to: &Connection, src: &str, dst: &str) -> DbResult<()> {
    let fields = cols(from, src)?.into_iter().collect::<BTreeSet<_>>();
    let columns = cols(to, dst)?
        .into_iter()
        .filter(|s| fields.contains(s))
        .map(|s| quote(&s))
        .collect::<Vec<_>>()
        .join(",");
    if columns.is_empty() {
        return Err(DbError::invalid_arg(format!(
            "备份数据表 {dst} 的结构不兼容"
        )));
    }
    copy(
        from,
        to,
        dst,
        &format!("SELECT {columns} FROM {}", quote(src)),
    )
}
fn copy(from: &Connection, to: &Connection, table: &str, source: &str) -> DbResult<()> {
    let mut st = from.prepare(source)?;
    let cnt = st.column_count();
    let columns = st
        .column_names()
        .into_iter()
        .map(quote)
        .collect::<Vec<_>>()
        .join(",");
    let q = vec!["?"; cnt].join(",");
    let mut insert = to.prepare(&format!(
        "INSERT INTO {}({columns}) VALUES({q})",
        quote(table)
    ))?;
    let mut rows = st.query([])?;
    while let Some(row) = rows.next()? {
        let data = (0..cnt)
            .map(|i| row.get::<_, Sql>(i))
            .collect::<Result<Vec<_>, _>>()?;
        insert.execute(params_from_iter(data))?;
    }
    Ok(())
}
fn insert_json(db: &Connection, t: &str, row: &Value) -> DbResult<()> {
    // The only accepted column names come from the bundled source schema.
    let fields = cols(db, t)?;
    let col = fields
        .iter()
        .map(|s| quote(s))
        .collect::<Vec<_>>()
        .join(",");
    let q = vec!["?"; fields.len()].join(",");
    let vals = fields.iter().map(|k| match &row[k] {
        Value::String(s) => Sql::Text(s.clone()),
        Value::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .unwrap_or_else(|| Sql::Real(n.as_f64().unwrap())),
        _ => Sql::Null,
    });
    db.execute(
        &format!("INSERT INTO {}({col}) VALUES({q})", quote(t)),
        params_from_iter(vals),
    )?;
    Ok(())
}

#[path = "publish_music.rs"]
mod publish;
