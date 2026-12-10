//! Library-scoped classification. A dedicated read-only SQLite connection retains the source
//! pager and its frozen provider context across menu, evidence and playback membership requests.
use crate::{DbError, DbResult, TwilightDb, library::get_browse_revision_conn};
use crossbeam_channel::{Sender, bounded};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use rusqlite::{Connection, OpenFlags, functions::FunctionFlags, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, RwLock},
};
pub mod playback;
struct Job {
    op: &'static str,
    q: Value,
    contexts: BTreeMap<String, String>,
    separators: String,
    done: Sender<DbResult<Value>>,
}
#[derive(Clone)]
pub struct Reader {
    send: Sender<Job>,
}
impl Reader {
    pub fn open(path: &Path) -> DbResult<Self> {
        let path = path.to_owned();
        let (tx, rx) = crossbeam_channel::unbounded::<Job>();
        let (ready, result) = bounded(1);
        std::thread::Builder::new()
            .name("genre-library-reader".into())
            .spawn(move || {
                let owner = Owner::new(path);
                match owner {
                    Err(e) => {
                        let _ = ready.send(Err(e));
                    }
                    Ok(mut owner) => {
                        let _ = ready.send(Ok(()));
                        while let Ok(j) = rx.recv() {
                            let _ = j.done.send(owner.run(j.op, j.q, j.contexts, &j.separators));
                        }
                    }
                }
            })?;
        result.recv().map_err(|_| DbError::ChannelClosed)??;
        Ok(Self { send: tx })
    }
    pub fn read(
        &self,
        op: &'static str,
        q: Value,
        contexts: BTreeMap<String, String>,
        separators: &str,
    ) -> DbResult<Value> {
        let (done, rx) = bounded(1);
        self.send
            .send(Job {
                op,
                q,
                contexts,
                separators: separators.into(),
                done,
            })
            .map_err(|_| DbError::ChannelClosed)?;
        rx.recv().map_err(|_| DbError::ChannelClosed)?
    }
}
struct Owner {
    ctx: Context,
    _vm: Runtime,
    c: Rc<Connection>,
    aliases: Arc<RwLock<HashMap<String, String>>>,
    content: i64,
    split: Arc<RwLock<String>>,
    policy: Option<BTreeMap<String, String>>,
}
impl Owner {
    fn new(path: PathBuf) -> DbResult<Self> {
        let c = Rc::new(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?);
        c.execute_batch("PRAGMA temp_store=MEMORY;")?;
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        let aliases = Arc::new(RwLock::new(HashMap::<String, String>::new()));
        let a = aliases.clone();
        c.create_scalar_function("genre_browse_collection", 1, flags, move |ctx| {
            Ok(ctx
                .get::<Option<String>>(0)?
                .and_then(|key| a.read().unwrap().get(&key).cloned()))
        })?;
        let focus_aliases = aliases.clone();
        c.create_scalar_function("focus_collection", 1, flags, move |ctx| {
            Ok(ctx.get::<Option<String>>(0)?.and_then(|key| focus_aliases.read().unwrap().get(&key).cloned()))
        })?;
        let split = Arc::new(RwLock::new(";/".to_string()));
        let sp = split.clone();
        let sep = split.clone();
        c.create_scalar_function("te_genre_separators", 0, flags, move |_| {
            Ok(sep.read().unwrap().clone())
        })?;
        c.create_scalar_function("te_genre_values",2,flags,move|ctx|{
      let raw=ctx.get::<String>(0)?;let values=if ctx.get::<bool>(1)?{crate::identity::split_genre_values_with_separators(&raw,&sp.read().unwrap())}else{
        let v:Vec<Value>=serde_json::from_str(&raw).map_err(|e|rusqlite::Error::UserFunctionError(Box::new(e)))?;
        v.iter().filter_map(|v|v.as_str().or_else(||v["value"].as_str()).map(str::to_owned)).collect()
      };let mut seen=std::collections::BTreeSet::new();let mut out=vec![];for v in values{let norm=super::normalize_genre_token(&v);if !norm.is_empty()&&seen.insert(norm.clone()){out.push(json!({"value":v.trim_matches(|c:char|c.is_whitespace()||c=='\u{feff}'),"normalized":norm}));}}Ok(serde_json::to_string(&out).unwrap())})?;
        c.execute_batch(include_str!("projections.sql"))?;
        c.execute_batch(include_str!("remote_focus_projections.sql"))?;
        crate::schema::configure_reader_connection(&c)?;
        let vm = Runtime::new().map_err(DbError::invalid_arg)?;
        vm.set_max_stack_size(4 * 1024 * 1024);
        vm.set_memory_limit(96 * 1024 * 1024);
        let ctx = Context::full(&vm).map_err(DbError::invalid_arg)?;
        let conn = c.clone();
        let rev = c.clone();
        ctx.with(|ctx| {
            let g = ctx.globals();
            g.set(
                "__genreUuid",
                Function::new(ctx.clone(), || uuid::Uuid::new_v4().to_string())?,
            )?;
            g.set(
                "__genreRevision",
                Function::new(ctx.clone(), move |scope: String| -> rquickjs::Result<i64> {
                    get_browse_revision_conn(&rev, &scope).map_err(|e| {
                        rquickjs::Error::new_from_js_message("revision", "number", e.to_string())
                    })
                })?,
            )?;
            g.set(
                "__genreRead",
                Function::new(
                    ctx.clone(),
                    move |mode: String, sql: String, args: String| {
                        crate::metadata_work::sql(&conn, &mode, &sql, &args)
                            .unwrap_or_else(|e| json!({"error":e.to_string()}))
                            .to_string()
                    },
                )?,
            )?;
            ctx.eval::<(), _>(include_str!("../../assets/genre-reader.js"))
        })
        .map_err(DbError::invalid_arg)?;
        Ok(Self {
            ctx,
            _vm: vm,
            c,
            aliases,
            content: -1,
            split,
            policy: None,
        })
    }
    fn run(
        &mut self,
        op: &str,
        q: Value,
        contexts: BTreeMap<String, String>,
        separators: &str,
    ) -> DbResult<Value> {
        let tx = self.c.unchecked_transaction()?;
        let content = get_browse_revision_conn(&tx, "library")?;
        if op == "status" {
            return Ok(
                json!({"changed":self.policy.as_ref().is_some_and(|m|m!=&contexts)||*self.split.read().unwrap()!=separators,"revisions":{"genresRevision":get_browse_revision_conn(&tx,"genres")?,"catalogRevision":get_browse_revision_conn(&tx,"catalog")?,"contentRevision":content,"metadataRevision":get_browse_revision_conn(&tx,"metadata")?}}),
            );
        }
        if self.content != content {
            let mut st=tx.prepare("SELECT album_key,album_key FROM albums UNION ALL SELECT alias_key,canonical_album_key FROM album_key_aliases")?;
            let map = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<HashMap<String, String>, _>>()?;
            *self.aliases.write().unwrap() = map;
            self.content = content;
        }
        let reset = *self.split.read().unwrap() != separators;
        self.policy = Some(contexts.clone());
        *self.split.write().unwrap() = separators.into();
        let v = self.ctx.with(|ctx| -> DbResult<Value> {
            let f: Function = ctx
                .globals()
                .get("runGenreRead")
                .map_err(DbError::invalid_arg)?;
            let raw: String = f
                .call((
                    op,
                    q.to_string(),
                    json!({"platformContexts":contexts,"reset":reset}).to_string(),
                ))
                .catch(&ctx)
                .map_err(|e| DbError::invalid_arg(e.to_string()))?;
            let value: Value = serde_json::from_str(&raw)?;
            if value["nativeFailure"] == "STALE_REVISION" {
                return Err(DbError::GenreBrowseChanged);
            }
            Ok(value)
        })?;
        tx.commit()?;
        Ok(v)
    }
}

/// Persist a complete manual set (including the empty set) or return to automatic evidence.
/// The clicked target must still be in the live library, and the authority must still match
/// the revision of the evidence the user is editing.
pub fn persist_override(db: &TwilightDb, input: &Value) -> DbResult<i64> {
    let target = &input["target"];
    let kind = target["kind"].as_str().unwrap_or("");
    let id = target["id"].as_str().unwrap_or("");
    let rev = input["revision"]
        .as_i64()
        .filter(|v| *v >= 0)
        .ok_or_else(|| DbError::invalid_arg("流派修订无效"))?;
    if !matches!(kind, "source" | "collection")
        || id.is_empty()
        || id.contains('\0')
        || id.encode_utf16().count() > 8192
    {
        return Err(DbError::invalid_arg("流派目标无效"));
    }
    let ids = match input.get("genreIds") {
        Some(Value::Null) => None,
        Some(Value::Array(a)) if a.len() <= 200 => {
            let mut ids = std::collections::BTreeSet::new();
            for i in a {
                ids.insert(
                    i.as_str()
                        .filter(|s| {
                            !s.trim().is_empty()
                                && s.encode_utf16().count() <= 8192
                                && !s.contains('\0')
                        })
                        .ok_or_else(|| DbError::invalid_arg("流派集合无效"))?
                        .to_owned(),
                );
            }
            Some(ids)
        }
        _ => return Err(DbError::invalid_arg("流派集合无效")),
    };
    db.write(|tx|{let actual=get_browse_revision_conn(tx,"genres")?;if actual!=rev{return Err(DbError::StaleRevision{expected:rev,actual})}
      let exists=if kind=="source"{tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id WHERE s.id=?)",[id],|r|r.get::<_,bool>(0))?}else{tx.query_row("SELECT EXISTS(SELECT 1 FROM albums WHERE album_key=?1) OR EXISTS(SELECT 1 FROM catalog_sources s JOIN catalog_memberships m ON m.source_id=s.id WHERE s.provider<>'local' AND s.album_key=?1 AND typeof(json_extract(s.payload,'$.albumId'))='text' AND length(trim(json_extract(s.payload,'$.albumId'),char(9,10,11,12,13,32,160,5760,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8232,8233,8239,8287,12288,65279)))>0)",[id],|r|r.get(0))?};
      if !exists{return Err(DbError::NotFound("当前分类目标已离开音乐库".into()))}
      if kind=="source"{
        let old:Option<String>=tx.query_row("SELECT (SELECT t.id FROM catalog_sources s JOIN tracks t ON t.id=s.track_id AND t.source=s.provider WHERE s.id=?1 AND t.id<>?1)",[id],|r|r.get(0))?;
        if let Some(old)=old{tx.execute("DELETE FROM music_genre_overrides WHERE target_kind='source' AND target_id=?",[&old])?;tx.execute("DELETE FROM music_genre_entity_links WHERE target_key=? AND source='override'",[super::target_entity_link_key("source",&old)])?;}
      }
      let link=super::target_entity_link_key(kind,id);let now=crate::library::now_epoch_ms();tx.execute("DELETE FROM music_genre_entity_links WHERE target_key=? AND source='override'",[&link])?;
      if let Some(ids)=&ids{for g in ids{if !super::genre_exists(tx,g)?{return Err(DbError::NotFound("流派不存在".into()))}}
        tx.execute("INSERT INTO music_genre_overrides VALUES(?,?,?,?) ON CONFLICT(target_kind,target_id) DO UPDATE SET genre_ids_json=excluded.genre_ids_json,updated_at=excluded.updated_at",params![kind,id,serde_json::to_string(ids)?,now])?;
        for g in ids{tx.execute("INSERT INTO music_genre_entity_links(target_key,genre_id,source,updated_at) VALUES(?,?,'override',?)",params![link,g,now])?;}
      }else{tx.execute("DELETE FROM music_genre_overrides WHERE target_kind=? AND target_id=?",params![kind,id])?;}
      crate::library::bump_browse_revision_tx(tx,"genres",now)
    })
}
