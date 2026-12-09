//! Original remote contracts use the same native values, identities and SQLite writer as desktop.
use crate::{DbError, DbResult, TwilightDb, library::get_browse_revision_conn};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
#[path = "remote_playlists.rs"]
mod playlists;
pub use playlists::{playlist_add_sources, playlist_catalog, playlist_edit, playlist_members};
#[path="remote_library_query.rs"]mod query;
pub use query::plan as query_plan;

fn invalid() -> DbError {
    DbError::invalid_arg("远程曲库请求参数无效")
}
fn text<'a>(p: &'a Value, key: &str) -> DbResult<&'a str> {
    p[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(invalid)
}
fn revision(p: &Value, key: &str) -> DbResult<i64> {
    p[key].as_i64().filter(|v| *v >= 0).ok_or_else(invalid)
}
pub fn fence(c: &Connection, scope: &str, expected: i64) -> DbResult<()> {
    let actual = get_browse_revision_conn(c, scope)?;
    if actual != expected {
        return Err(DbError::StaleRevision { expected, actual });
    }
    Ok(())
}
fn kind(c: &Connection, id: &str, preference: bool) -> DbResult<String> {
    let kind: Option<String> = c
        .query_row("SELECT kind FROM catalog_entities WHERE id=?", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let k = kind.ok_or_else(|| DbError::NotFound("音乐实体已不存在".into()))?;
    if !matches!(k.as_str(), "recording" | "release")
        && !(preference && matches!(k.as_str(), "artist" | "work"))
    {
        return Err(invalid());
    }
    Ok(k)
}
fn personal_detail(c: &Connection, id: &str, preference: bool) -> DbResult<Value> {
    let k = kind(c, id, preference)?;
    if k=="artist"&&!c.query_row("SELECT EXISTS(SELECT 1 FROM metadata_identity_links WHERE entity_id=?1 AND kind='artist' AND state='confirmed') OR EXISTS(SELECT 1 FROM music_exploration_refs WHERE entity_id=?1)",[id],|r|r.get::<_,bool>(0))? {return Err(invalid())}
    let target = crate::personal_target::resolve(c, id, &k)?;
    let (scope, table, column, token) = if preference {
        (
            "preferences",
            "personal_preference_values",
            "state",
            "preferencesRevision",
        )
    } else {
        (
            "ratings",
            "personal_rating_values",
            "steps",
            "ratingsRevision",
        )
    };
    let v:Option<Value>=c.query_row(&format!("SELECT {column},revision,updated_at FROM {table} WHERE target_key=?"),[&target.key],|r|Ok(json!({column:if preference{json!(r.get::<_,String>(0)?)}else{json!(r.get::<_,Option<i64>>(0)? )},"revision":r.get::<_,i64>(1)?,"updatedAt":r.get::<_,i64>(2)?}))).optional()?;
    Ok(
        json!({"entityId":id,"kind":k,"scope":target.scope,"value":v,"token":{token:get_browse_revision_conn(c,scope)?,"linkRevision":target.link_revision,"targetKey":target.key}}),
    )
}
pub fn personal(db: &TwilightDb, name: &str, p: &Value) -> DbResult<Value> {
    let preference = name.starts_with("preferences.");
    let id = text(p, "entityId")?;
    if name.ends_with(".set") {
        return db.write(|tx|{
            let current=personal_detail(tx,id,preference)?;
            if current["token"]!=p["token"]{return Err(DbError::StaleRevision{expected:0,actual:1})}
            let key=current["token"]["targetKey"].as_str().ok_or_else(invalid)?;let now=crate::library::now_epoch_ms();
            if preference {
                let state=match p["state"].as_str(){Some("none")=>crate::PreferenceState::None,Some("favorite")=>crate::PreferenceState::Favorite,Some("ban")=>crate::PreferenceState::Ban,_=>return Err(invalid())};
                crate::music_preferences::store_value(tx,key,state,if state==crate::PreferenceState::None{"clear"}else{"set"},now)?;
                if current["kind"]=="recording"{crate::music_preferences::sync_remote_favorite(tx,id,key,state==crate::PreferenceState::Favorite,now)?;}
            }else{
                let steps=if p["steps"].is_null(){None}else{Some(p["steps"].as_i64().filter(|v|(1..=10).contains(v)).ok_or_else(invalid)?)};
                crate::music_ratings::store_value(tx,key,steps,if steps.is_none(){"clear"}else{"set"},now)?;
            }
            personal_detail(tx,id,preference)
        });
    }
    db.read(|c|{let tx=c.unchecked_transaction()?;let offset=p["offset"].as_u64().unwrap_or(0) as usize;let limit=p["limit"].as_u64().unwrap_or(20) as usize;
        if name.ends_with(".detail"){return personal_detail(&tx,id,preference)}
        if name.ends_with(".history"){
            let mut d=personal_detail(&tx,id,preference)?;let key=d["token"]["targetKey"].as_str().unwrap();
            let (table,column)=if preference{("personal_preference_history","state")}else{("personal_rating_history","steps")};
            let total:i64=tx.query_row(&format!("SELECT count(*) FROM {table} WHERE target_key=?"),[key],|r|r.get(0))?;
            let mut st=tx.prepare(&format!("SELECT id,{column},revision,changed_at,reason FROM {table} WHERE target_key=?1 ORDER BY id DESC LIMIT ?2 OFFSET ?3"))?;
            let items=st.query_map(params![key,limit,offset],|r|Ok(json!({"seq":r.get::<_,i64>(0)?,column:if preference{json!(r.get::<_,String>(1)?)}else{json!(r.get::<_,Option<i64>>(1)?)},"revision":r.get::<_,Option<i64>>(2)?,"updatedAt":r.get::<_,i64>(3)?,"reason":r.get::<_,String>(4)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            d.as_object_mut().unwrap().remove("token");d.as_object_mut().unwrap().remove("value");d["items"]=json!(items);d["total"]=json!(total);d["offset"]=json!(offset);return Ok(d)
        }
        let k=kind(&tx,id,preference)?;let identity:String=tx.query_row("SELECT identity FROM catalog_entities WHERE id=?",[id],|r|r.get(0))?;
        let from=if matches!(k.as_str(),"artist"|"work"){
            "FROM catalog_entities e WHERE e.id=?1 AND e.identity='source' AND (e.kind='work' OR EXISTS(SELECT 1 FROM metadata_identity_links WHERE entity_id=e.id AND kind='artist' AND state='confirmed') OR EXISTS(SELECT 1 FROM music_exploration_refs WHERE entity_id=e.id))".to_owned()
        }else if identity=="source"{"FROM catalog_entities e WHERE e.id=?1".into()}else{let column=if k=="recording"{"recording_id"}else{"release_id"};format!("FROM catalog_entities e WHERE e.identity='source' AND e.id IN(SELECT DISTINCT s.{column} FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=?1)")};
        let total:i64=tx.query_row(&format!("SELECT count(*) {from}"),[id],|r|r.get(0))?;
        let mut st=tx.prepare(&format!("SELECT e.id,e.kind,e.title,e.artist {from} ORDER BY e.id LIMIT ?2 OFFSET ?3"))?;
        let items=st.query_map(params![id,limit,offset],|r|Ok(json!({"id":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"artist":r.get::<_,String>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"entityId":id,"offset":offset,"total":total,"items":items}))
    })
}

pub fn saved_focus(db: &TwilightDb, name: &str, p: &Value) -> DbResult<Value> {
    db.write(|tx|{let now=crate::library::now_epoch_ms();let id=if name=="focus.saved.create"{format!("focus:{}",uuid::Uuid::new_v4())}else{text(p,"id")?.to_owned()};let mut changed=true;
        let display=if matches!(name,"focus.saved.create"|"focus.saved.rename"){let s=text(p,"name")?.nfkc().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");let norm=crate::focus_store::normalize_focus_name(&s);if tx.query_row("SELECT EXISTS(SELECT 1 FROM personal_focus_presets WHERE normalized_name=?1 AND id<>?2)",params![norm,id],|r|r.get::<_,bool>(0))?{return Err(DbError::invalid_arg("Focus 名称已存在"))}Some((s,norm))}else{None};
        if name=="focus.saved.create"{fence(tx,"focus",revision(p,"savedRevision")?)?;let (display,norm)=display.unwrap();tx.execute("INSERT INTO personal_focus_presets(id,name,normalized_name,description,ast_json,sort_order,is_pinned,created_at,updated_at,name_revision,query_revision) VALUES(?1,?2,?3,'',?4,0,0,?5,?5,1,1)",params![id,display,norm,p["query"].to_string(),now])?;}
        else{let old:Option<(String,String,i64,i64)>=tx.query_row("SELECT name,ast_json,name_revision,query_revision FROM personal_focus_presets WHERE id=?",[&id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;let old=old.ok_or_else(||DbError::NotFound("Focus已删除".into()))?;
            for (field,actual) in [("nameRevision",old.2),("queryRevision",old.3)]{if let Some(expected)=p[field].as_i64()&&expected!=actual{return Err(DbError::StaleRevision{expected,actual})}}
            match name{
                "focus.saved.rename"=>{let (display,norm)=display.unwrap();changed=display!=old.0;if changed{tx.execute("UPDATE personal_focus_presets SET name=?2,normalized_name=?3,name_revision=name_revision+1,updated_at=?4 WHERE id=?1",params![id,display,norm,now])?;}},
                "focus.saved.update"=>{let mut before:Value=serde_json::from_str(&old.1)?;let mut after=p["query"].clone();if before.get("scope").is_none(){before["scope"]="library".into()}if after.get("scope").is_none(){after["scope"]="library".into()}changed=before!=after;if changed{tx.execute("UPDATE personal_focus_presets SET ast_json=?2,query_revision=query_revision+1,updated_at=?3 WHERE id=?1",params![id,p["query"].to_string(),now])?;}},
                "focus.saved.delete"=>{tx.execute("DELETE FROM personal_focus_presets WHERE id=?",[&id])?;},_=>return Err(invalid())}
        }
        let revision=if changed{crate::library::bump_browse_revision_tx(tx,"focus",now)?}else{get_browse_revision_conn(tx,"focus")?};
        if name=="focus.saved.delete"{return Ok(json!({"savedRevision":revision,"deletedId":id}))}
        let item=tx.query_row("SELECT name,ast_json,name_revision,query_revision,updated_at FROM personal_focus_presets WHERE id=?",[&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?)))?;
        Ok(json!({"savedRevision":revision,"item":{"id":id,"name":item.0,"query":serde_json::from_str::<Value>(&item.1)?,"nameRevision":item.2,"queryRevision":item.3,"updatedAt":item.4}}))
    })
}
pub fn focus_queue(
    db: &TwilightDb,
    token: &Value,
    items: &[crate::queue::QueueInsertItem],
    index: usize,
) -> DbResult<crate::queue::LibraryQueueSnapshot> {
    db.write(|tx| {
        for (scope, key) in [
            ("focus", "savedRevision"),
            ("catalog", "catalogRevision"),
            ("library", "contentRevision"),
            ("genres", "genresRevision"),
            ("metadata", "metadataRevision"),
            ("ratings", "ratingsRevision"),
            ("preferences", "preferencesRevision"),
            ("tags", "tagsRevision"),
            ("tagLinks", "linkRevision"),
            ("albumHistory", "historyRevision"),
        ] {
            fence(tx, scope, revision(token, key)?)?;
        }
        if token["expiresAt"]
            .as_i64()
            .is_some_and(|n| n <= crate::library::now_epoch_ms())
        {
            return Err(DbError::GenreBrowseChanged);
        }
        crate::queue::create_queue_tx(
            tx,
            None,
            items,
            crate::queue::QueueOrder::Original,
            Some(crate::queue::QueuePlayMode::Sequential),
            Some(index),
            "focus",
            None,
        )
    })
}
