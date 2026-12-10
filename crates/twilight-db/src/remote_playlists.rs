use super::*;
use crate::library::{bump_browse_revision_tx, now_epoch_ms};
use std::collections::HashSet;
fn iso(c: &Connection, ms: i64) -> DbResult<String> {
    Ok(c.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?1/1000.0,'unixepoch')",
        [ms],
        |r| r.get(0),
    )?)
}
pub fn playlist_catalog(db: &TwilightDb, p: &Value) -> DbResult<Value> {
    db.read(|c|{let tx=c.unchecked_transaction()?;let revision=get_browse_revision_conn(&tx,"playlists")?;if let Some(v)=p["revision"].as_i64(){fence(&tx,"playlists",v)?}
        let offset=p["offset"].as_u64().unwrap_or(0);let limit=p["limit"].as_u64().unwrap_or(200);let total:i64=tx.query_row("SELECT count(*) FROM playlists",[],|r|r.get(0))?;
        let mut st=tx.prepare("SELECT p.id,p.name,p.kind,p.cover_ref,p.is_favorites_backing,p.created_at,p.updated_at,p.metadata_json,(SELECT count(*) FROM playlist_items i WHERE i.playlist_id=p.id) FROM playlists p LEFT JOIN playlist_catalog_order o ON o.playlist_id=p.id ORDER BY o.position,p.created_at,p.id LIMIT ?1 OFFSET ?2")?;
        let mut rows=st.query(params![limit,offset])?;let mut items=vec![];while let Some(row)=rows.next()?{let metadata:Value=serde_json::from_str(&row.get::<_,String>(7)?)?;let kind:String=row.get(2)?;
            items.push(json!({"id":row.get::<_,String>(0)?,"name":row.get::<_,String>(1)?,"kind":if kind=="aggregate"{"aggregate"}else{"manual"},"count":row.get::<_,i64>(8)?,"cover":row.get::<_,Option<String>>(3)?,"isDefault":row.get::<_,bool>(4)?,"createdAt":iso(&tx,row.get(5)?)?,"updatedAt":iso(&tx,row.get(6)?)?,"pinnedAt":metadata["pinnedAt"],"imported":kind=="imported"}));}
        Ok(json!({"revision":revision,"offset":offset,"total":total,"items":items}))
    })
}
pub fn playlist_members(db: &TwilightDb, p: &Value) -> DbResult<Value> {
    let id = text(p, "id")?;
    let expected = revision(p, "revision")?;
    db.read(|c|{let tx=c.unchecked_transaction()?;fence(&tx,"playlists",expected)?;
        let kind:Option<String>=tx.query_row("SELECT kind FROM playlists WHERE id=?",[id],|r|r.get(0)).optional()?;let kind=kind.ok_or_else(||DbError::NotFound("歌单不存在".into()))?;
        let offset=p["offset"].as_u64().unwrap_or(0) as usize;let limit=p["limit"].as_u64().unwrap_or(200) as usize;let search=if kind=="imported"{p["search"].as_str().unwrap_or("").trim().to_lowercase()}else{String::new()};
        let sort=match if kind=="imported"{p["sort"].as_str().unwrap_or("playlist")}else{"playlist"}{"playlist"=>"i.position","title"=>"title COLLATE NOCASE,i.position","artist"=>"artist COLLATE NOCASE,i.position","album"=>"album COLLATE NOCASE,i.position","duration"=>"duration,i.position",_=>return Err(invalid())};
        let from="FROM playlist_items i LEFT JOIN tracks t ON t.id=i.track_id AND t.source=i.source AND (i.portable_path='' OR i.portable_path=t.portable_path) WHERE i.playlist_id=?1";
        let mut st=tx.prepare(&format!("SELECT i.entry_id,i.position,i.track_id,i.snapshot_json,i.external_entry_json,coalesce(json_extract(i.external_entry_json,'$.original.title'),t.title,json_extract(i.snapshot_json,'$.title'),'') title,coalesce(json_extract(i.external_entry_json,'$.original.artist'),t.artist,json_extract(i.snapshot_json,'$.artist'),'') artist,coalesce(json_extract(i.external_entry_json,'$.original.album'),t.album,json_extract(i.snapshot_json,'$.album'),'') album,coalesce(json_extract(i.external_entry_json,'$.original.duration'),t.duration,json_extract(i.snapshot_json,'$.duration'),0) duration,t.id {from} ORDER BY {sort}"))?;
        let mut rows=st.query([id])?;let mut all=vec![];
        while let Some(row)=rows.next()?{let title:String=row.get(5)?;let artist:String=row.get(6)?;let album:String=row.get(7)?;if !search.is_empty()&&![&title,&artist,&album].iter().any(|s|s.to_lowercase().contains(&search)){continue}
            let entry:String=row.get(0)?;let raw:Option<String>=row.get(3)?;let external:Option<String>=row.get(4)?;
            let mut track=raw.map(|s|serde_json::from_str::<Value>(&s)).transpose()?.unwrap_or(Value::Null);
            if let Some(local)=row.get::<_,Option<String>>(9)?&&let Some(t)=crate::library::get_track_by_id_conn(&tx,&local)?{track=crate::music_search::track_data(&tx,&t)?;}
            if kind=="imported"{let ex:Value=external.map(|s|serde_json::from_str(&s)).transpose()?.unwrap_or(Value::Null);track=ex["resolution"]["track"].clone();}
            all.push(json!({"id":entry,"position":row.get::<_,usize>(1)?,"track":track,"imported":kind=="imported"}));
        }
        let offset=if let Some(anchor)=p["anchorId"].as_str(){all.iter().position(|r|r["id"]==anchor).map(|i|i/limit*limit).unwrap_or(offset)}else{offset};
        let total=all.len();let items=all.into_iter().skip(offset).take(limit).collect::<Vec<_>>();Ok(json!({"revision":expected,"offset":offset,"total":total,"items":items}))
    })
}
pub fn playlist_add_sources(db: &TwilightDb, p: &Value) -> DbResult<Value> {
    db.write(|tx| {
        fence(tx, "playlists", revision(p, "revision")?)?;
        fence(tx, "catalog", revision(p, "catalogRevision")?)?;
        let tracks = p["sourceIds"]
            .as_array()
            .ok_or_else(invalid)?
            .iter()
            .map(|id| {
                crate::catalog::resolve_source_conn(tx, id.as_str().ok_or_else(invalid)?)
                    .and_then(|v| v.ok_or_else(|| DbError::NotFound("音源已移除".into())))
            })
            .collect::<DbResult<Vec<_>>>()?;
        crate::playlist_membership::append_tx(tx, text(p, "id")?, &tracks, now_epoch_ms())?;
        Ok(json!({"revision":get_browse_revision_conn(tx,"playlists")?}))
    })
}
fn compact(tx: &rusqlite::Transaction<'_>, id: &str) -> DbResult<()> {
    let entries = {
        let mut st = tx
            .prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=? ORDER BY position")?;
        st.query_map([id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (i, e) in entries.into_iter().enumerate() {
        tx.execute(
            "UPDATE playlist_items SET position=?3,external_entry_json=CASE WHEN external_entry_json IS NULL THEN NULL ELSE json_set(external_entry_json,'$.position',?3) END WHERE playlist_id=?1 AND entry_id=?2",
            params![id, e, i],
        )?;
    }
    Ok(())
}
pub fn playlist_edit(db: &TwilightDb, p: &Value) -> DbResult<Value> {
    db.write(|tx|{fence(tx,"playlists",revision(p,"revision")?)?;let e=&p["edit"];let action=text(e,"kind")?;let now=now_epoch_ms();let mut created=None;
        if action=="create"{let name=crate::playlist_lifecycle::normalize_playlist_name(text(e,"name")?)?;let aggregate=e["aggregate"]==true;let kind=if aggregate{"aggregate"}else{"manual"};
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?1 AND (kind='aggregate')=?2)",params![name,aggregate],|r|r.get::<_,bool>(0))?{return Err(invalid())}
            let id=format!("pl_{}",uuid::Uuid::new_v4());tx.execute("INSERT INTO playlists(id,name,kind,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![id,name,kind,now])?;created=Some(id);
        }else{
            let id=text(e,"id")?;let head:Option<(String,bool,String)>=tx.query_row("SELECT kind,is_favorites_backing,metadata_json FROM playlists WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;let (kind,default,raw)=head.ok_or_else(||DbError::NotFound("歌单不存在".into()))?;
            match action{
                "rename"|"copy"=>{let name=crate::playlist_lifecycle::normalize_playlist_name(text(e,"name")?)?;if tx.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?1 AND (kind='aggregate')=?2 AND id<>?3)",params![name,kind=="aggregate",id],|r|r.get::<_,bool>(0))?{return Err(invalid())}
                    if action=="rename"{tx.execute("UPDATE playlists SET name=?2,revision=revision+1,updated_at=?3 WHERE id=?1",params![id,name,now])?;}else{let new=format!("pl_{}",uuid::Uuid::new_v4());tx.execute("INSERT INTO playlists(id,name,kind,description,cover_ref,is_favorites_backing,aggregate_rule_json,external_source_path,revision,created_at,updated_at,metadata_json) SELECT ?1,?2,kind,description,cover_ref,0,aggregate_rule_json,external_source_path,1,?3,?3,metadata_json FROM playlists WHERE id=?4",params![new,name,now,id])?;tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json) SELECT ?1,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at,external_entry_json FROM playlist_items WHERE playlist_id=?2",params![new,id])?;created=Some(new);}
                },
                "delete"=>{if !default{tx.execute("DELETE FROM playlists WHERE id=?",[id])?;}},
                "cover"=>{let cover=e["cover"].as_str();if let Some(data)=cover{crate::personal_artwork::Bitmap::from_data_url(data).map_err(DbError::invalid_arg)?;}tx.execute("UPDATE playlists SET cover_ref=?2,revision=revision+1,updated_at=?3 WHERE id=?1",params![id,cover,now])?;},
                "pin"=>{let mut meta:Value=serde_json::from_str(&raw)?;if e["pinned"]==true{meta["pinnedAt"]=iso(tx,now)?.into()}else{meta.as_object_mut().ok_or_else(invalid)?.remove("pinnedAt");}tx.execute("UPDATE playlists SET metadata_json=?2,revision=revision+1,updated_at=?3 WHERE id=?1",params![id,meta.to_string(),now])?;},
                "remove"|"move"|"reorder"|"importRemove"=>{
                    let ids=e[if action=="importRemove"{"entryIds"}else{"ids"}].as_array().ok_or_else(invalid)?.iter().map(|v|v.as_str().map(str::to_owned).ok_or_else(invalid)).collect::<DbResult<HashSet<_>>>()?;
                    let rows={let mut st=tx.prepare("SELECT entry_id,track_id,snapshot_json FROM playlist_items WHERE playlist_id=? ORDER BY position")?;st.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?};
                    let selected=rows.iter().filter(|r|ids.contains(&r.0)).collect::<Vec<_>>();if selected.len()!=ids.len(){return Err(invalid())}
                    if action=="reorder"{let target=e["target"].as_u64().ok_or_else(invalid)? as usize;let mut remaining=rows.iter().filter(|r|!ids.contains(&r.0)).map(|r|r.0.clone()).collect::<Vec<_>>();let before=rows.iter().take(target).filter(|r|ids.contains(&r.0)).count();let insert=target.saturating_sub(before).min(remaining.len());remaining.splice(insert..insert,selected.iter().map(|r|r.0.clone()));for (index,entry) in remaining.into_iter().enumerate(){tx.execute("UPDATE playlist_items SET position=?3,external_entry_json=CASE WHEN external_entry_json IS NULL THEN NULL ELSE json_set(external_entry_json,'$.position',?3) END WHERE playlist_id=?1 AND entry_id=?2",params![id,entry,index])?;}}
                    else if kind=="imported"{if action!="importRemove"{return Err(invalid())}let mut meta:Value=serde_json::from_str(&raw)?;let data=meta["imported"].as_object_mut().ok_or_else(invalid)?;let generation=data.get("generation").cloned().ok_or_else(invalid)?;if data.get("refreshGeneration").is_none_or(Value::is_null){data.insert("refreshGeneration".into(),generation);}data.insert("generation".into(),uuid::Uuid::new_v4().to_string().into());data.insert("locallyEdited".into(),true.into());let rev=data["membershipRevision"].as_u64().ok_or_else(invalid)?;data.insert("membershipRevision".into(),(rev+1).into());for entry in &ids{tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",params![id,entry])?;}compact(tx,id)?;tx.execute("UPDATE playlists SET metadata_json=?2 WHERE id=?1",params![id,meta.to_string()])?;}
                    else{if action=="importRemove"{return Err(invalid())}if action=="move"{let target=text(e,"targetId")?;if target!=id{let tracks=selected.iter().map(|r|r.2.as_ref().map(|s|serde_json::from_str(s)).transpose().map_err(DbError::from).and_then(|v|if let Some(v)=v{Ok(v)}else{let t=crate::library::get_track_by_id_conn(tx,&r.1)?.ok_or_else(invalid)?;crate::music_search::track_data(tx,&t)})).collect::<DbResult<Vec<_>>>()?;crate::playlist_membership::append_tx(tx,target,&tracks,now)?;}else{return Ok(json!({"revision":get_browse_revision_conn(tx,"playlists")?}))}}
                        crate::playlist_membership::remove_tx(tx,id,&selected.iter().map(|r|r.1.clone()).collect(),now)?;
                    }
                    tx.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",params![id,now])?;
                },_=>return Err(invalid())
            }
        }
        let revision=bump_browse_revision_tx(tx,"playlists",now)?;let mut out=json!({"revision":revision});if let Some(id)=created{out["id"]=id.into()}Ok(out)
    })
}
