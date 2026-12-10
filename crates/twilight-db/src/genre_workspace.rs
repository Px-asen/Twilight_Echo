use super::*;
use crate::genre_alias_index::GenreAliases;
use serde_json::{Value as V, json};

fn invalid() -> DbError {
    DbError::invalid_arg("无效的流派分类参数")
}
fn text(v: &V, max: usize) -> DbResult<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0') && s.encode_utf16().count() <= max)
        .ok_or_else(invalid)
}
fn safe_uint(v: &V) -> DbResult<i64> {
    v.as_i64()
        .filter(|v| (0..=9_007_199_254_740_991).contains(v))
        .ok_or_else(invalid)
}
fn keys(v: &V, allowed: &[&str]) -> DbResult<()> {
    if v.as_object()
        .is_some_and(|m| m.keys().all(|k| allowed.contains(&k.as_str())))
    {
        Ok(())
    } else {
        Err(invalid())
    }
}
fn parent(v: &V) -> DbResult<Option<&str>> {
    if v.is_null() {
        Ok(None)
    } else {
        Ok(Some(text(v, 8192)?))
    }
}
fn rev(c: &Connection) -> DbResult<i64> {
    crate::library::get_browse_revision_conn(c, "genres")
}
fn fence(c: &Connection, expected: i64) -> DbResult<()> {
    let actual = rev(c)?;
    if actual != expected {
        return Err(DbError::StaleRevision { expected, actual });
    }
    Ok(())
}
fn paging(q: &V) -> DbResult<(i64, i64)> {
    let offset = q.get("offset").map(safe_uint).transpose()?.unwrap_or(0);
    let limit = q.get("limit").map(safe_uint).transpose()?.unwrap_or(100);
    if !(1..=200).contains(&limit) {
        return Err(invalid());
    }
    Ok((offset, limit))
}
fn search(q: &V) -> DbResult<&str> {
    match q.get("search") {
        None => Ok(""),
        Some(v) => v
            .as_str()
            .filter(|s| s.encode_utf16().count() <= 512)
            .ok_or_else(invalid),
    }
}
fn tree(c: &Connection, q: &V, rev: i64) -> DbResult<V> {
    keys(q, &["parentId", "search", "offset", "limit", "revision"])?;
    let filter = q.get("parentId").map(parent).transpose()?;
    let query = search(q)?.trim().to_lowercase();
    let (offset, limit) = paging(q)?;
    let sql = "FROM music_genres g WHERE (?1=0 OR (?2 IS NULL AND NOT EXISTS(SELECT 1 FROM music_genre_edges WHERE child_genre_id=g.id)) OR EXISTS(SELECT 1 FROM music_genre_edges WHERE child_genre_id=g.id AND parent_genre_id=?2)) AND (instr(lower(name),?3)>0 OR instr(lower(name_en),?3)>0)";
    let total: i64 = c.query_row(
        &format!("SELECT count(*) {sql}"),
        params![filter.is_some(), filter.flatten(), query],
        |r| r.get(0),
    )?;
    let mut st=c.prepare_cached(&format!("SELECT id,name,name_en,dictionary_version,user_modified,(SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id=g.id ORDER BY parent_genre_id LIMIT 1),(SELECT count(*) FROM music_genre_edges WHERE parent_genre_id=g.id) {sql} ORDER BY name_en,id LIMIT ?4 OFFSET ?5"))?;
    let mut parents=c.prepare_cached("WITH RECURSIVE up(id) AS (SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id=?1 UNION SELECT e.parent_genre_id FROM up JOIN music_genre_edges e ON e.child_genre_id=up.id) SELECT id FROM up")?;
    let mut rows = st.query(params![
        filter.is_some(),
        filter.flatten(),
        query,
        limit,
        offset
    ])?;
    let mut items = Vec::new();
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let ancestors = parents
            .query_map([&id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        items.push(json!({"id":id,"name":r.get::<_,String>(1)?,"nameEn":r.get::<_,String>(2)?,"dictionaryVersion":r.get::<_,i64>(3)?,"userModified":r.get::<_,bool>(4)?,"parentId":r.get::<_,Option<String>>(5)?,"childCount":r.get::<_,i64>(6)?,"ancestorIds":ancestors}));
    }
    Ok(json!({"revision":rev,"dictionaryVersion":1,"total":total,"offset":offset,"items":items}))
}
fn unmapped(c: &Connection, q: &V, rev: i64) -> DbResult<V> {
    keys(
        q,
        &[
            "provider",
            "search",
            "includeIgnored",
            "offset",
            "limit",
            "revision",
        ],
    )?;
    let (offset, limit) = paging(q)?;
    let term = normalize_genre_token(search(q)?);
    let scope = q.get("provider").map(|v| text(v, 128)).transpose()?;
    let show = q
        .get("includeIgnored")
        .map(|v| v.as_bool().ok_or_else(invalid))
        .transpose()?
        .unwrap_or(false);
    let aliases = GenreAliases::load(c)?;
    // Keep only the current target's de-duplication set, not every target in the library.
    let mut st=c.prepare_cached("SELECT e.target_kind,e.target_id,e.provider,e.values_json,0 FROM music_genre_evidence e WHERE (?1 IS NULL OR e.provider=?1) AND (e.target_kind='collection' OR EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=e.target_id) OR EXISTS(SELECT 1 FROM tracks t WHERE t.id=e.target_id)) UNION ALL SELECT 'source',coalesce((SELECT cs.id FROM catalog_sources cs WHERE cs.provider=t.source AND cs.track_id=t.id AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=cs.id) ORDER BY cs.id LIMIT 1),t.id),coalesce(nullif(t.source,''),'local'),t.genre,1 FROM tracks t WHERE t.genre<>'' AND (?1 IS NULL OR coalesce(nullif(t.source,''),'local')=?1) ORDER BY 1,2")?;
    let mut rows = st.query([scope])?;
    let mut current = None;
    let mut seen = HashSet::new();
    let mut groups: BTreeMap<(String, String), (String, bool, usize)> = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let target = (r.get::<_, String>(0)?, r.get::<_, String>(1)?);
        if current.as_ref() != Some(&target) {
            current = Some(target);
            seen.clear();
        }
        let provider: String = r.get(2)?;
        let raw: String = r.get(3)?;
        let values = if r.get::<_, bool>(4)? {
            split_genre_values(&raw)
        } else {
            serde_json::from_str::<Vec<V>>(&raw)?
                .into_iter()
                .filter_map(|v| {
                    v.as_str()
                        .or_else(|| v["value"].as_str())
                        .map(str::to_owned)
                })
                .collect()
        };
        for value in values {
            let n = normalize_genre_token(&value);
            if n.is_empty() || !n.contains(&term) || aliases.mapped(&provider, &n).is_some() {
                continue;
            }
            let ignored = aliases.ignored(&provider, &n);
            if ignored && !show {
                continue;
            }
            let key = (provider.clone(), n);
            let first = seen.insert(key.clone());
            let group = groups
                .entry(key)
                .or_insert_with(|| (value.clone(), ignored, 0));
            if value < group.0 {
                group.0 = value
            }
            group.2 += usize::from(first);
        }
    }
    let total = groups.len();
    let items=groups.into_iter().skip(offset as usize).take(limit as usize).map(|((provider,normalized),(value,ignored,count))|json!({"provider":provider,"normalized":normalized,"value":value,"ignored":ignored,"targetCount":count})).collect::<Vec<_>>();
    Ok(json!({"revision":rev,"offset":offset,"total":total,"items":items}))
}
pub fn workspace_read(db: &TwilightDb, tree_query: &V, raw_query: &V) -> DbResult<V> {
    db.read(|c|{let tx=c.unchecked_transaction()?;let revision=rev(&tx)?;
        for q in [tree_query,raw_query]{if let Some(r)=q.get("revision"){fence(&tx,safe_uint(r)?)?}}
        let page=json!({"tree":tree(&tx,tree_query,revision)?,"unmapped":unmapped(&tx,raw_query,revision)?});
        tx.commit()?;Ok(page)})
}
fn ensure_node(c: &Connection, id: &str) -> DbResult<()> {
    if genre_exists(c, id)? {
        Ok(())
    } else {
        Err(DbError::NotFound("流派不存在".into()))
    }
}
fn check_parent(c: &Connection, id: &str, p: Option<&str>) -> DbResult<()> {
    if let Some(p) = p {
        ensure_node(c, p)?;
        if p == id || is_genre_reachable_conn(c, id, p)? {
            return Err(DbError::invalid_arg("流派父级不能形成循环"));
        }
    }
    Ok(())
}
fn create(tx: &rusqlite::Transaction<'_>, v: &V, now: i64) -> DbResult<String> {
    let name = text(&v["name"], 512)?.trim();
    let en = text(&v["nameEn"], 512)?.trim();
    let p = parent(&v["parentId"])?;
    let id = format!("genre:user:{}", uuid::Uuid::new_v4());
    check_parent(tx, &id, p)?;
    let (slug, _) = allocate_unique_slug_and_id(tx, name, en)?;
    tx.execute("INSERT INTO music_genres(id,slug,name,name_en,dictionary_version,user_modified,created_at,updated_at) VALUES(?1,?2,?3,?4,0,1,?5,?5)",params![id,slug,name,en,now])?;
    if let Some(p) = p {
        tx.execute("INSERT INTO music_genre_edges VALUES(?,?)", params![p, id])?;
    }
    Ok(id)
}
pub fn workspace_edit(db: &TwilightDb, v: &V) -> DbResult<i64> {
    db.write(|tx|{fence(tx,safe_uint(&v["revision"])?)?;let now=now_epoch_ms();
        match v["action"].as_str(){
            Some("create")=>{keys(v,&["revision","action","name","nameEn","parentId"])?;create(tx,v,now)?;}
            Some("update")=>{
                keys(v,&["revision","action","genreId","name","nameEn","parentId"])?;let id=text(&v["genreId"],8192)?;ensure_node(tx,id)?;
                let name=v.get("name").map(|n|text(n,512).map(str::trim)).transpose()?;let en=v.get("nameEn").map(|n|text(n,512).map(str::trim)).transpose()?;
                let p=v.get("parentId").map(parent).transpose()?;
                if name.is_none()&&en.is_none()&&p.is_none(){return Err(invalid())}
                if let Some(p)=p{check_parent(tx,id,p)?;tx.execute("DELETE FROM music_genre_edges WHERE child_genre_id=?",[id])?;
                    if let Some(p)=p{tx.execute("INSERT INTO music_genre_edges VALUES(?,?)",params![p,id])?;}}
                tx.execute("UPDATE music_genres SET name=coalesce(?2,name),name_en=coalesce(?3,name_en),user_modified=1,updated_at=?4 WHERE id=?1",params![id,name,en,now])?;
            }
            Some("delete")=>{
                keys(v,&["revision","action","genreId","replacement"])?;
                let id=text(&v["genreId"],8192)?;ensure_node(tx,id)?;let rep=parent(v.get("replacement").ok_or_else(invalid)?)?;check_parent(tx,id,rep)?;
                let children=tx.prepare("SELECT child_genre_id FROM music_genre_edges WHERE parent_genre_id=?")?.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                for child in children{tx.execute("UPDATE music_genres SET user_modified=1,updated_at=?2 WHERE id=?1",params![child,now])?;if let Some(rep)=rep{tx.execute("INSERT OR IGNORE INTO music_genre_edges VALUES(?,?)",params![rep,child])?;}}
                tx.execute("UPDATE music_genre_scoped_aliases SET genre_id=?2,ignored=0,user_modified=1 WHERE genre_id=?1",params![id,rep])?;
                if let Some(rep)=rep{
                    tx.execute("UPDATE music_genre_aliases SET genre_id=?2 WHERE genre_id=?1",params![id,rep])?;
                    tx.execute("INSERT OR IGNORE INTO music_genre_entity_links(target_key,genre_id,source,updated_at) SELECT target_key,?2,source,?3 FROM music_genre_entity_links WHERE genre_id=?1",params![id,rep,now])?;
                }
                rewrite_overrides_for_removed_genre(tx,id,rep,now)?;
                rewrite_transferred_genres(tx,id,rep)?;
                tx.execute("DELETE FROM music_genres WHERE id=?",[id])?;
            }
            _=>return Err(invalid()),
        }
        bump_browse_revision_tx(tx,"genres",now)
    })
}
pub fn workspace_map(db: &TwilightDb, v: &V) -> DbResult<i64> {
    keys(
        v,
        &[
            "revision", "provider", "value", "genreId", "ignored", "create",
        ],
    )?;
    let expected = safe_uint(&v["revision"])?;
    let provider = text(&v["provider"], 128)?;
    let raw = text(&v["value"], 32768)?;
    let ignored = v
        .get("ignored")
        .map(|b| b.as_bool().ok_or_else(invalid))
        .transpose()?
        .unwrap_or(false);
    db.write(|tx|{fence(tx,expected)?;let now=now_epoch_ms();
        let id=if let Some(new)=v.get("create"){
            if ignored||v.get("genreId").is_some(){return Err(invalid())}keys(new,&["name","nameEn","parentId"])?;Some(create(tx,new,now)?)
        }else{let id=parent(v.get("genreId").ok_or_else(invalid)?)?;if ignored&&id.is_some(){return Err(invalid())}
            if let Some(id)=id{ensure_node(tx,id)?}id.map(str::to_owned)};
        let norm=normalize_genre_token(raw);
        tx.execute("DELETE FROM music_genre_aliases WHERE alias=?1 AND EXISTS(SELECT 1 FROM music_genre_scoped_aliases WHERE normalized=?1 AND genre_id=music_genre_aliases.genre_id)",[&norm])?;
        if id.is_none()&&!ignored{tx.execute("DELETE FROM music_genre_scoped_aliases WHERE provider=? AND normalized=?",params![provider,norm])?;}
        else{tx.execute("INSERT INTO music_genre_scoped_aliases(provider,normalized,raw_value,genre_id,ignored,normalization_version,user_modified) VALUES(?1,?2,?3,?4,?5,1,1) ON CONFLICT(provider,normalized) DO UPDATE SET raw_value=excluded.raw_value,genre_id=excluded.genre_id,ignored=excluded.ignored,user_modified=1",params![provider,norm,raw,id,ignored])?;}
        bump_browse_revision_tx(tx,"genres",now)
    })
}

fn rewrite_transferred_genres(
    tx: &Connection,
    id: &str,
    replacement: Option<&str>,
) -> DbResult<()> {
    let Some(raw) = tx
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    let mut data: V = serde_json::from_str(&raw)?;
    let mut changed = false;
    for table in ["music_genre_alias_bridges", "music_genre_import_nodes"] {
        if let Some(rows) = data[table].as_array_mut() {
            for r in rows {
                if r["genre_id"].as_str() == Some(id) {
                    r["genre_id"] = json!(replacement);
                    if table == "music_genre_alias_bridges" {
                        r["ignored"] = json!(0);
                    }
                    changed = true;
                }
            }
        }
    }
    if let Some(rows) = data["music_genre_import_overrides"].as_array_mut() {
        for r in rows {
            let Some(raw) = r["genre_ids"].as_str() else {
                continue;
            };
            let mut ids: Vec<String> = serde_json::from_str(raw)?;
            if ids.iter().any(|v| v == id) {
                let mut seen = HashSet::new();
                ids = ids
                    .into_iter()
                    .filter_map(|v| {
                        if v == id {
                            replacement.map(str::to_owned)
                        } else {
                            Some(v)
                        }
                    })
                    .filter(|v| seen.insert(v.clone()))
                    .collect();
                r["genre_ids"] = json!(serde_json::to_string(&ids)?);
                changed = true;
            }
        }
    }
    if changed {
        tx.execute("UPDATE app_kv_domains SET payload_json=?1,revision=revision+1,updated_at=?2 WHERE domain='backup:music-transport'",params![serde_json::to_string(&data)?,now_epoch_ms()])?;
    }
    Ok(())
}
