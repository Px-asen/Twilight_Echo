#[path = "legacy_genre_facts.rs"]
mod facts;
use super::*;
use crate::DbError;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Node {
    name: String,
    english: String,
    parents: Vec<String>,
    version: i64,
    edited: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Alias {
    provider: String,
    norm: String,
    raw: String,
    id: Option<String>,
    ignored: bool,
    version: i64,
    edited: bool,
}
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Dictionary {
    nodes: BTreeMap<String, Node>,
    aliases: BTreeMap<String, Alias>,
}
fn slot(a: &Alias) -> String {
    serde_json::json!([a.provider, a.norm]).to_string()
}
fn source(c: &Connection) -> DbResult<Dictionary> {
    let mut d = Dictionary::default();
    let mut st = c.prepare(
        "SELECT id,name,name_en,parent_id,dictionary_version,user_modified FROM music_genres",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        d.nodes.insert(
            r.get(0)?,
            Node {
                name: r.get(1)?,
                english: r.get(2)?,
                parents: r.get::<_, Option<String>>(3)?.into_iter().collect(),
                version: r.get(4)?,
                edited: r.get(5)?,
            },
        );
    }
    if table_exists(c, "music_genre_aliases")? {
        let q=if c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('music_genre_aliases') WHERE name='user_modified')",[],|r|r.get::<_,bool>(0))?{
            "SELECT provider,normalized,value,genre_id,ignored,normalization_version,user_modified FROM music_genre_aliases"
        }else{"SELECT provider,normalized,value,genre_id,ignored,normalization_version,0 FROM music_genre_aliases"};
        let mut st = c.prepare(q)?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let a = Alias {
                provider: r.get(0)?,
                norm: r.get(1)?,
                raw: r.get(2)?,
                id: r.get(3)?,
                ignored: r.get(4)?,
                version: r.get(5)?,
                edited: r.get(6)?,
            };
            d.aliases.insert(slot(&a), a);
        }
    }
    Ok(d)
}
fn defaults() -> DbResult<Dictionary> {
    let mut d = Dictionary::default();
    let nodes: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../assets/genre_dictionary_v1.json"))?;
    for n in nodes {
        let id = n["id"].as_str().unwrap();
        d.nodes.insert(
            id.into(),
            Node {
                name: n["name"].as_str().unwrap().into(),
                english: n["english"].as_str().unwrap().into(),
                parents: n["parent"]
                    .as_str()
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                version: 1,
                edited: false,
            },
        );
        for raw in n["aliases"].as_array().unwrap() {
            let v = raw.as_str().unwrap();
            let a = Alias {
                provider: "*".into(),
                norm: crate::genre_store::normalize_genre_token(v),
                raw: v.into(),
                id: Some(id.into()),
                ignored: false,
                version: 1,
                edited: false,
            };
            d.aliases.insert(slot(&a), a);
        }
    }
    Ok(d)
}
fn conflict(key: &str) -> DbError {
    DbError::Sync(format!(
        "原版和 GPUI 的流派「{key}」均有修改，请核对后重试。"
    ))
}
fn merge<T: Clone + Eq>(
    prior: Option<&T>,
    native: Option<&T>,
    incoming: Option<&T>,
    key: &str,
) -> DbResult<Option<T>> {
    if native == incoming || prior == incoming {
        return Ok(native.cloned());
    }
    if native == prior {
        return Ok(incoming.cloned());
    }
    Err(conflict(key))
}
fn native_node(tx: &Transaction<'_>, id: &str) -> DbResult<Option<Node>> {
    let n = tx
        .query_row(
            "SELECT name,name_en,dictionary_version,user_modified FROM music_genres WHERE id=?",
            [id],
            |r| {
                Ok(Node {
                    name: r.get(0)?,
                    english: r.get(1)?,
                    version: r.get(2)?,
                    edited: r.get(3)?,
                    parents: vec![],
                })
            },
        )
        .optional()?;
    let Some(mut n) = n else { return Ok(None) };
    n.parents=tx.prepare("SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id=? ORDER BY parent_genre_id")?.query_map([id],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(n))
}
fn merged_node(
    prior: Option<&Node>,
    local: Option<&Node>,
    next: Option<&Node>,
    key: &str,
) -> DbResult<Option<Node>> {
    if let (Some(p), Some(l), Some(n)) = (prior, local, next) {
        let field = |p: &String, l: &String, n: &String| {
            merge(Some(p), Some(l), Some(n), key).map(Option::unwrap)
        };
        return Ok(Some(Node {
            name: field(&p.name, &l.name, &n.name)?,
            english: field(&p.english, &l.english, &n.english)?,
            version: merge(Some(&p.version), Some(&l.version), Some(&n.version), key)?.unwrap(),
            edited: merge(Some(&p.edited), Some(&l.edited), Some(&n.edited), key)?.unwrap(),
            parents: merge(Some(&p.parents), Some(&l.parents), Some(&n.parents), key)?.unwrap(),
        }));
    }
    merge(prior, local, next, key)
}
#[cfg(test)]
pub(super) fn sync_legacy_genres(legacy:&mut Connection,db:&TwilightDb,now:i64,report:&mut LegacySyncReport)->DbResult<()>{
    let path=PathBuf::from(legacy.path().ok_or_else(||DbError::Sync("旧流派数据库缺少路径".into()))?);
    sync_legacy_genres_from(legacy,&path,db,now,report)
}
pub(super) fn sync_legacy_genres_from(legacy:&mut Connection,original_path:&Path,db:&TwilightDb,now:i64,report:&mut LegacySyncReport)->DbResult<()>{
    if !table_exists(legacy, "music_genres")? {
        return Ok(());
    }
    let origin = fs::canonicalize(original_path)?
    .to_string_lossy()
    .replace('\\', "/");
    #[cfg(windows)]
    let origin = origin.to_lowercase();
    let domain = format!("legacy_genres:v2:{origin}");
    let mut incoming = source(legacy)?;
    let has_alias = table_exists(legacy, "music_genre_aliases")?;
    let stock = defaults()?;
    let count=db.write(move |tx|{
        let wm=read_watermark(tx,&domain)?;
        let first=wm.watermark_text.is_empty();
        let prior:Dictionary=if first{Dictionary::default()}else{serde_json::from_str(&wm.watermark_text)?};
        if !has_alias{incoming.aliases=prior.aliases.clone();}

        let mut nodes=Vec::new();let mut aliases=Vec::new();
        for id in prior.nodes.keys().chain(incoming.nodes.keys()).collect::<BTreeSet<_>>(){
            let native=native_node(tx,id)?;let next=incoming.nodes.get(id);
            if !first && prior.nodes.get(id)==next{continue}
            let mut base=prior.nodes.get(id).or_else(||first.then(||stock.nodes.get(id)).flatten());
            // Recognize the exact format written by the old importer, without classifying an edited native record as imported.
            if first && let (Some(l),Some(n))=(native.as_ref(),next)
                && l.english.is_empty() && !l.edited && l.version==0 && l.name==n.name && tx.query_row(
                  "SELECT description=?2 AND slug=?3 FROM music_genres WHERE id=?1",params![id,n.english,format!("{}:{}",id.to_lowercase(),n.english.to_lowercase())],|r|r.get::<_,bool>(0))? {base=native.as_ref();}
            let desired=merged_node(base,native.as_ref(),next,id)?;
            if desired!=native{nodes.push((id.clone(),desired));}
        }
        for k in prior.aliases.keys().chain(incoming.aliases.keys()).collect::<BTreeSet<_>>(){
            let next=incoming.aliases.get(k);
            if !first&&prior.aliases.get(k)==next{continue}
            let a=next.or_else(||prior.aliases.get(k)).unwrap();
            let local=tx.query_row("SELECT raw_value,genre_id,ignored,normalization_version,user_modified FROM music_genre_scoped_aliases WHERE provider=? AND normalized=?",params![a.provider,a.norm],|r|Ok(Alias{provider:a.provider.clone(),norm:a.norm.clone(),raw:r.get(0)?,id:r.get(1)?,ignored:r.get(2)?,version:r.get(3)?,edited:r.get(4)?})).optional()?;
            let base=prior.aliases.get(k).or_else(||first.then(||stock.aliases.get(k)).flatten());
            let desired=merge(base,local.as_ref(),next,&a.raw)?;
            if desired!=local{aliases.push((a.provider.clone(),a.norm.clone(),desired));}
        }
        for (id,n) in &nodes{if let Some(n)=n{
            // Keep native slugs, descriptions and creation timestamps. Use an independent slug only when a custom node occupies the requested one.
            let initial=id.strip_prefix("genre:").unwrap_or(id);
            let slug=if tx.query_row("SELECT EXISTS(SELECT 1 FROM music_genres WHERE slug=?1 AND id<>?2)",params![initial,id],|r|r.get::<_,bool>(0))?{format!("import:{}",uuid::Uuid::new_v4())}else{initial.to_owned()};
            tx.execute("INSERT INTO music_genres(id,slug,name,name_en,dictionary_version,user_modified,is_builtin,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8) ON CONFLICT(id) DO UPDATE SET name=excluded.name,name_en=excluded.name_en,dictionary_version=excluded.dictionary_version,user_modified=excluded.user_modified,updated_at=excluded.updated_at",params![id,slug,n.name,n.english,n.version,n.edited,stock.nodes.contains_key(id),now])?;
        }}
        for (id,_) in &nodes{tx.execute("DELETE FROM music_genre_edges WHERE child_genre_id=?",[id])?;}
        for (id,n) in &nodes{if let Some(n)=n{for parent in &n.parents{
            if crate::genre_store::is_genre_reachable_conn(tx,id,parent)?{return Err(conflict(id))}
            tx.execute("INSERT INTO music_genre_edges VALUES(?,?)",params![parent,id])?;
        }}}
        for (p,k,a) in &aliases{
            if let Some(a)=a{tx.execute("INSERT INTO music_genre_scoped_aliases(provider,normalized,raw_value,genre_id,ignored,normalization_version,user_modified) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(provider,normalized) DO UPDATE SET raw_value=excluded.raw_value,genre_id=excluded.genre_id,ignored=excluded.ignored,normalization_version=excluded.normalization_version,user_modified=excluded.user_modified",params![p,k,a.raw,a.id,a.ignored,a.version,a.edited])?;}
            else{tx.execute("DELETE FROM music_genre_scoped_aliases WHERE provider=? AND normalized=?",params![p,k])?;}
        }
        let changed_facts=facts::apply(tx,legacy,&origin,now)?;
        for (id,n) in &nodes{if n.is_none(){
            let linked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM music_genre_edges WHERE parent_genre_id=?1 UNION ALL SELECT 1 FROM music_genre_entity_links WHERE genre_id=?1 UNION ALL SELECT 1 FROM music_genre_aliases WHERE genre_id=?1 UNION ALL SELECT 1 FROM music_genre_scoped_aliases WHERE genre_id=?1 UNION ALL SELECT 1 FROM music_genre_overrides o,json_each(o.genre_ids_json) v WHERE v.value=?1 UNION ALL SELECT 1 FROM personal_focus_presets p,json_tree(p.ast_json) v WHERE v.atom=?1
              UNION ALL SELECT 1 FROM app_kv_domains d,json_each(d.payload_json,'$.music_genre_import_nodes') n WHERE d.domain='backup:music-transport' AND n.value->>'$.genre_id'=?1
              UNION ALL SELECT 1 FROM app_kv_domains d,json_each(d.payload_json,'$.music_genre_alias_bridges') n WHERE d.domain='backup:music-transport' AND n.value->>'$.genre_id'=?1
              UNION ALL SELECT 1 FROM app_kv_domains d,json_each(d.payload_json,'$.music_genre_import_overrides') n,json_each(n.value->>'$.genre_ids') v WHERE d.domain='backup:music-transport' AND v.value=?1)",[id],|r|r.get(0))?;
            if linked{return Err(conflict(id))}
            tx.execute("DELETE FROM music_genres WHERE id=?",[id])?;
        }}
        if !nodes.is_empty()||!aliases.is_empty()||changed_facts{crate::library::bump_browse_revision_tx(tx,"genres",now)?;}
        if first || prior!=incoming {write_watermark(tx,&domain,&WatermarkRecord{watermark_text:serde_json::to_string(&incoming)?,..Default::default()},now)?;}
        Ok(nodes.len())
    })?;
    report.genres_synced += count;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Connection, TwilightDb) {
        let dir = tempfile::tempdir().unwrap();
        let c = Connection::open(dir.path().join("music-library.sqlite")).unwrap();
        c.execute_batch("CREATE TABLE music_genres(id TEXT PRIMARY KEY,name TEXT,name_en TEXT,parent_id TEXT,dictionary_version INTEGER,user_modified INTEGER);
        CREATE TABLE music_genre_aliases(provider TEXT,normalized TEXT,value TEXT,genre_id TEXT,ignored INTEGER,normalization_version INTEGER,user_modified INTEGER,PRIMARY KEY(provider,normalized));
        INSERT INTO music_genres VALUES ('genre:rock','摇滚','Rock',NULL,1,0),('genre:user:shoegaze','盯鞋','Shoegaze','genre:rock',0,1);
        INSERT INTO music_genre_aliases VALUES('custom','shoegazing','Shoegazing','genre:user:shoegaze',0,1,1),('qq','soft','Soft',NULL,1,1,1);").unwrap();
        (dir, c, TwilightDb::open_in_memory().unwrap())
    }
    fn run(c: &mut Connection, db: &TwilightDb) -> DbResult<usize> {
        let mut r = LegacySyncReport::default();
        sync_legacy_genres(c, db, 100, &mut r)?;
        Ok(r.genres_synced)
    }
    #[test]
    fn source_dictionary_import_is_origin_scoped_and_three_way() {
        let (_d, mut c, db) = fixture();
        assert_eq!(run(&mut c, &db).unwrap(), 1);
        assert_eq!(run(&mut c, &db).unwrap(), 0);
        let view = |db: &TwilightDb| {
            db.read(|cx|Ok(cx.query_row("SELECT name,name_en,dictionary_version,user_modified FROM music_genres WHERE id='genre:user:shoegaze'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i32>(2)?,r.get::<_,bool>(3)?)))?)).unwrap()
        };
        assert_eq!(view(&db), ("盯鞋".into(), "Shoegaze".into(), 0, true));
        db.write(|t| {
            t.execute(
                "UPDATE music_genres SET name='我的盯鞋' WHERE id='genre:user:shoegaze'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        c.execute(
            "UPDATE music_genres SET name_en='Shoegazing' WHERE id='genre:user:shoegaze'",
            [],
        )
        .unwrap();
        run(&mut c, &db).unwrap();
        assert_eq!(view(&db), ("我的盯鞋".into(), "Shoegazing".into(), 0, true));
        c.execute_batch("UPDATE music_genres SET name='源端改名' WHERE id='genre:user:shoegaze';UPDATE music_genre_aliases SET ignored=0,genre_id='genre:rock' WHERE provider='qq'").unwrap();
        assert!(matches!(run(&mut c, &db), Err(DbError::Sync(_))));
        let read = |db: &TwilightDb| {
            db.read(|cx|Ok(cx.query_row("SELECT ignored FROM music_genre_scoped_aliases WHERE provider='qq' AND normalized='soft'",[],|r|r.get::<_,bool>(0))?)).unwrap()
        };
        assert!(
            read(&db),
            "failed import published its alias before its nodes"
        );
        c.execute(
            "UPDATE music_genres SET name='我的盯鞋' WHERE id='genre:user:shoegaze'",
            [],
        )
        .unwrap();
        run(&mut c, &db).unwrap();
        assert!(!read(&db));
    }
    #[test]
    fn source_removal_preserves_local_dependants_until_a_safe_merge_is_possible() {
        let (_d, mut c, db) = fixture();
        run(&mut c, &db).unwrap();
        db.write(|tx|{tx.execute("INSERT INTO music_genre_entity_links VALUES('native-only','genre:user:shoegaze','user',0)",[])?;Ok(())}).unwrap();
        c.execute_batch("DELETE FROM music_genre_aliases WHERE genre_id='genre:user:shoegaze';DELETE FROM music_genres WHERE id='genre:user:shoegaze';").unwrap();
        assert!(matches!(run(&mut c, &db), Err(DbError::Sync(_))));
        db.write(|tx| {
            assert_eq!(
                tx.query_row(
                    "SELECT count(*) FROM music_genre_scoped_aliases WHERE provider='custom'",
                    [],
                    |r| r.get::<_, i32>(0)
                )?,
                1
            );
            tx.execute(
                "DELETE FROM music_genre_entity_links WHERE target_key='native-only'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        run(&mut c, &db).unwrap();
        db.read(|cx| {
            assert_eq!(
                cx.query_row(
                    "SELECT count(*) FROM music_genres WHERE id='genre:user:shoegaze'",
                    [],
                    |r| r.get::<_, i32>(0)
                )?,
                0
            );
            Ok(())
        })
        .unwrap();
    }
}
