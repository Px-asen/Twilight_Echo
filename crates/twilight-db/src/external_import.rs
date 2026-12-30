//! Storage and bounded library queries for the first-party external playlist importer.
//! Drafts never enter the playlist table; complete commits share the legacy/native
//! occurrence format so re-import, literal duplicates, and normal queue playback agree.
use crate::{
    DbError, DbResult, TwilightDb,
    identity::normalize_portable_library_path,
    library::{
        self, LibraryPagedReader, LibraryQuery, bump_browse_revision_tx, get_browse_revision_conn,
        now_epoch_ms,
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;
fn stale() -> DbError {
    DbError::invalid_arg("歌单在预览期间被修改，请重新读取后更新")
}
fn id(v: &Value) -> DbResult<&str> {
    v["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| DbError::invalid_arg("缺少外部歌单 ID"))
}
fn doc(c: &Connection, id: &str) -> DbResult<Option<Value>> {
    let header:Option<(String,i64,i64,String)>=c.query_row("SELECT name,created_at,updated_at,metadata_json FROM playlists WHERE id=?1 AND kind='imported'",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    let Some((name, created, updated, meta)) = header else {
        return Ok(None);
    };
    let mut v: Value = serde_json::from_str(&meta)?;
    v["id"] = id.into();
    v["name"] = name.into();
    v["trackIds"] = json!([]);
    v["createdAt"] = created.into();
    v["updatedAt"] = updated.into();
    let mut q = c.prepare(
        "SELECT external_entry_json FROM playlist_items WHERE playlist_id=?1 ORDER BY position",
    )?;
    let items = q
        .query_map([id], |r| r.get::<_, String>(0))?
        .map(|s| Ok(serde_json::from_str(&s?)?))
        .collect::<DbResult<Vec<Value>>>()?;
    v["imported"]["entries"] = items.into();
    Ok(Some(v))
}
pub fn context(db: &TwilightDb, target: Option<&str>) -> DbResult<Value> {
    db.read(|conn|{
    let tx=conn.unchecked_transaction()?;
    let descriptors={let mut q=tx.prepare("SELECT id,name,kind FROM playlists")?;q.query_map([],|r|{
        let kind:String=r.get(2)?;let mut v=json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?});if kind=="aggregate"{v["kind"]="aggregate".into()}Ok(v)})?.collect::<Result<Vec<_>,_>>()?};
    let out=json!({"descriptors":descriptors,"revision":get_browse_revision_conn(&tx,"playlists")?,"target":target.map(|id|doc(&tx,id)).transpose()?.flatten()});tx.commit()?;Ok(out)
})
}
pub fn document(db: &TwilightDb, id: &str) -> DbResult<Value> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let d = doc(&tx, id)?.unwrap_or(Value::Null);
        tx.commit()?;
        Ok(d)
    })
}
pub fn commit(db: &TwilightDb, v: &Value) -> DbResult<Value> {
    let d = &v["doc"];
    let id = id(d)?;
    let entries = d["imported"]["entries"]
        .as_array()
        .ok_or_else(|| DbError::invalid_arg("歌单缺少成员"))?;
    if d["name"].as_str().is_none_or(|s| s.trim().is_empty())
        || entries.len() > 20_000
        || d["imported"]["complete"] != true
    {
        return Err(DbError::invalid_arg("歌单未完整读取或无效"));
    }
    let target = v["target"].as_str();
    db.write(|tx| {
        if v["expected"].as_i64() != Some(get_browse_revision_conn(tx, "playlists")?) {
            return Err(stale());
        }
        let kind: Option<String> = tx
            .query_row("SELECT kind FROM playlists WHERE id=?1", [id], |r| r.get(0))
            .optional()?;
        if (target.is_none() && kind.is_some())
            || (target.is_some() && (target != Some(id) || kind.as_deref() != Some("imported")))
        {
            return Err(stale());
        }
        let now = now_epoch_ms();
        crate::playlist_migration::write_document(tx, d, None, now)?;
        let revision = bump_browse_revision_tx(tx, "playlists", now)?;
        Ok(json!({"id":id,"revision":revision}))
    })
}
pub fn pending_ids(db: &TwilightDb) -> DbResult<Value> {
    db.read(|c|{let mut q=c.prepare("SELECT id FROM playlists WHERE kind='imported' AND EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=playlists.id AND json_extract(external_entry_json,'$.resolution.state')='pending')")?;Ok(q.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?.into())})
}
pub fn imported_ids(db: &TwilightDb) -> DbResult<Value> {
    db.read(|c| {
        let mut q = c.prepare("SELECT id FROM playlists WHERE kind='imported'")?;
        Ok(q.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into())
    })
}
pub fn apply(db: &TwilightDb, v: &Value) -> DbResult<bool> {
    let id = id(v)?;
    let generation = v["generation"].as_str().ok_or_else(stale)?;
    let updates = v["updates"].as_array().ok_or_else(stale)?;
    db.write(|tx|{
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND kind='imported' AND json_extract(metadata_json,'$.imported.generation')=?2)",params![id,generation],|r|r.get::<_,bool>(0))?{return Ok(false);}
        let mut changed=false;
        for u in updates{
            let entryid=u["entryId"].as_str().ok_or_else(stale)?;
            let raw:Option<String>=tx.query_row("SELECT external_entry_json FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",params![id,entryid],|r|r.get(0)).optional()?;
            let Some(raw)=raw else{continue;};let mut entry:Value=serde_json::from_str(&raw)?;
            if entry["revision"]!=u["revision"] || entry["resolution"]==u["resolution"]{continue;}
            entry["resolution"]=u["resolution"].clone();
            let (track_id,snap,source)=crate::playlist_migration::import_entry_snapshot(&entry)?;
            let path=normalize_portable_library_path(snap["filePath"].as_str().unwrap_or(""));
            tx.execute("UPDATE playlist_items SET track_id=?3,source=?4,portable_path=?5,portable_path_rev=?6,snapshot_json=?7,external_entry_json=?8 WHERE playlist_id=?1 AND entry_id=?2",params![id,entryid,track_id,source,path,crate::identity::reverse_playlist_path(&path),snap.to_string(),entry.to_string()])?;changed=true;
        }
        if changed{let now=now_epoch_ms();tx.execute("UPDATE playlists SET revision=revision+1 WHERE id=?1",[id])?;bump_browse_revision_tx(tx,"playlists",now)?;}Ok(true)
    })
}
pub fn detail(db: &TwilightDb, q: &Value) -> DbResult<Value> {
    let id = id(q)?;
    let needle = q["query"].as_str().unwrap_or("").trim().to_lowercase();
    let sort = match q["sort"].as_str() {
        Some("title") => {
            "json_extract(external_entry_json,'$.original.title') COLLATE NOCASE,position"
        }
        Some("artist") => {
            "json_extract(external_entry_json,'$.original.artist') COLLATE NOCASE,position"
        }
        Some("album") => {
            "json_extract(external_entry_json,'$.original.album') COLLATE NOCASE,position"
        }
        Some("duration") => {
            "coalesce(json_extract(external_entry_json,'$.original.duration'),0),position"
        }
        _ => "position",
    };
    db.read(|c|{
        let tx=c.unchecked_transaction()?;
        let (name,meta,revision):(String,String,i64)=tx.query_row("SELECT name,metadata_json,revision FROM playlists WHERE id=?1 AND kind='imported'",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or_else(||DbError::NotFound("外部歌单已被删除".into()))?;
        let imported=serde_json::from_str::<Value>(&meta)?["imported"].clone();
        let counts={let mut counts=json!({});let mut stmt=tx.prepare("SELECT json_extract(external_entry_json,'$.resolution.state'),COUNT(*) FROM playlist_items WHERE playlist_id=?1 GROUP BY 1")?;
            for row in stmt.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?{let (k,n)=row?;counts[k]=n.into();}counts};
        let filter="playlist_id=?1 AND (?2='' OR instr(lower(coalesce(json_extract(external_entry_json,'$.original.title'),'')||' '||coalesce(json_extract(external_entry_json,'$.original.artist'),'')||' '||coalesce(json_extract(external_entry_json,'$.original.album'),'')),?2)>0)";
        let filter=match q["sort"].as_str(){
            Some("unmatched")=>format!("{filter} AND json_extract(external_entry_json,'$.resolution.state') IN ('missing','ambiguous','pending')"),
            Some("failed")=>format!("{filter} AND json_extract(external_entry_json,'$.resolution.state') IN ('network','rate-limit','login','cancelled')"),
            _=>filter.to_string()
        };
        // Keep selection and Shift ranges aligned with the filtered order across all pages.
        let keys = tx.prepare(&format!("SELECT entry_id FROM playlist_items WHERE {filter} ORDER BY {sort}"))?
            .query_map(params![id,needle], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let total = keys.len() as i64;
        let offset=q["offset"].as_i64().unwrap_or(0).max(0).min(total.saturating_sub(1).max(0)/200*200);
        let rows={let mut stmt=tx.prepare(&format!("SELECT external_entry_json,(SELECT coalesce(cover_ref,cover_source) FROM tracks WHERE id=playlist_items.track_id AND source=playlist_items.source) FROM playlist_items WHERE {filter} ORDER BY {sort} LIMIT 200 OFFSET ?3"))?;
            stmt.query_map(params![id,needle,offset],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?)))?.map(|v|{let (raw,cover)=v?;let mut e:Value=serde_json::from_str(&raw)?;if let Some(obj)=e["original"].as_object_mut(){obj.remove("locations");}
                let art=e["original"].as_object_mut().and_then(|v|v.remove("cover"));
                if let Some(t)=e["resolution"].get_mut("track"){*t=json!({"id":t["id"],"source":t["source"],"title":t["title"],"artist":t["artist"],"cover":cover.map(Value::from).or_else(||t.get("cover").cloned()).or(art)});}
                let manual=e["manualBinding"].is_object();e.as_object_mut().unwrap().remove("manualBinding");e["manual"]=manual.into();Ok(e)}).collect::<DbResult<Vec<_>>>()?};
        let retry=tx.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 AND json_extract(external_entry_json,'$.resolution.state') IN ('missing','network','rate-limit','login','cancelled') AND json_extract(external_entry_json,'$.manualBinding') IS NULL ORDER BY position")?
            .query_map([id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
        let out=json!({"keys":keys,"playlistRevision":revision,"id":id,"name":name,"data":imported,"counts":counts,"retryIds":retry,"query":q["query"],"sort":q["sort"],"rows":rows,"total":total,"offset":offset,"revision":get_browse_revision_conn(&tx,"playlists")?});tx.commit()?;Ok(out)
    })
}
fn track(t: library::TrackRecord) -> DbResult<Value> {
    let mut v = serde_json::to_value(&t)?;
    v["filePath"] = t.portable_path.into();
    v["cover"] = t.cover_ref.into();
    Ok(v)
}
pub fn exact_paths(db: &TwilightDb, paths: &Value) -> DbResult<Value> {
    db.read(|c|{
    let tx=c.unchecked_transaction()?;let revision=get_browse_revision_conn(&tx,"library")?;
    let mut item=None;
    for p in paths.as_array().into_iter().flatten().take(200).filter_map(Value::as_str){
        let p=normalize_portable_library_path(p);
        let id:Option<String>=tx.query_row("SELECT id FROM tracks WHERE source='local' AND portable_path=?1 ORDER BY rowid_seq LIMIT 1",[&p],|r|r.get(0)).optional()?;
        if let Some(id)=id && let Some(t)=library::get_track_by_id_conn(&tx,&id)? && std::path::Path::new(&t.portable_path).is_file(){item=Some(track(t)?);break;}
    }tx.commit()?;Ok(json!({"revision":revision,"track":item}))
})
}
pub fn authorize(db: &TwilightDb, q: &Value) -> DbResult<bool> {
    let Some(t) = library::get_track_by_id(db, id(q)?)? else {
        return Ok(false);
    };
    Ok(t.source == "local"
        && q["path"]
            .as_str()
            .is_some_and(|p| normalize_portable_library_path(p) == t.portable_path)
        && std::path::Path::new(&t.portable_path).is_file())
}
pub fn local(db: &TwilightDb, q: &Value) -> DbResult<Value> {
    let query = LibraryQuery {
        search: Some(q["query"].as_str().unwrap_or("").to_owned()),
        source: Some("local".into()),
        ..Default::default()
    };
    let s = library::query_window_snapshot(db, &query)?;
    if q["revision"]
        .as_i64()
        .is_some_and(|r| r != s.library_revision)
    {
        return Err(DbError::invalid_arg("曲库在匹配期间发生变化，请重试"));
    }
    let page = LibraryPagedReader::default().hydrate_window(
        db,
        &s,
        q["offset"].as_u64().unwrap_or(0) as usize,
        (q["limit"].as_u64().unwrap_or(200) as usize).min(200),
    )?;
    let items = page
        .items
        .into_iter()
        .map(track)
        .collect::<DbResult<Vec<_>>>()?;
    Ok(json!({"total":s.total,"items":items,"revision":s.library_revision}))
}
pub fn playable(
    db: &TwilightDb,
    id: &str,
    entry: Option<&str>,
) -> DbResult<(crate::playlist_view::PlaylistSnapshot, usize)> {
    let mut s = crate::playlist_view::open_playlist(db, id, &Default::default())?;
    if s.playlist.kind != "imported" {
        return Err(stale());
    }
    let playable=db.read(|c|{
        let mut q=c.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 AND json_extract(external_entry_json,'$.resolution.state') IN ('local','streaming') AND json_type(external_entry_json,'$.resolution.track')='object'")?;
        Ok(q.query_map([id],|r|r.get::<_,String>(0))?.collect::<Result<HashSet<_>,_>>()?)
    })?;
    s.entry_ids = s
        .entry_ids
        .iter()
        .filter(|e| playable.contains(*e))
        .cloned()
        .collect::<Vec<_>>()
        .into();
    if s.entry_ids.is_empty() {
        return Err(DbError::invalid_arg("此歌单尚无可播放的歌曲"));
    }
    let index = entry
        .map(|e| {
            s.entry_ids
                .iter()
                .position(|id| id == e)
                .ok_or_else(|| DbError::invalid_arg("当前条目尚无可播放音源"))
        })
        .transpose()?
        .unwrap_or(0);
    Ok((s, index))
}
