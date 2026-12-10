//! Reader and writer for ordinary playlist file/cover commands. The desktop grants only the
//! selected document, never its referenced paths. Exact matches win; ambiguous suffixes skip.
use crate::{
    DbError, DbResult, TwilightDb,
    identity::{
        normalize_logical_track_text, normalize_portable_library_path, reverse_playlist_path,
    },
    library::{self, bump_browse_revision_tx, get_browse_revision_conn, now_epoch_ms},
    personal::PlaylistRecord,
    playlist_view,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;
fn target(c: &rusqlite::Connection, id: &str, name: &str) -> DbResult<()> {
    if c.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?1 AND name=?2 AND kind='manual' AND external_source_path IS NULL)",params![id,name],|r|r.get::<_,bool>(0))?{Ok(())}else{Err(DbError::invalid_arg("目标歌单已被重命名或删除，请重新选择"))}
}
pub fn set_cover(db: &TwilightDb, id: &str, name: &str, handle: &str) -> DbResult<()> {
    db.write(|tx| {
        target(tx, id, name)?;
        let now = now_epoch_ms();
        tx.execute(
            "UPDATE playlists SET cover_ref=?2,revision=revision+1,updated_at=?3 WHERE id=?1",
            params![id, handle, now],
        )?;
        bump_browse_revision_tx(tx, "playlists", now)?;
        Ok(())
    })
}
pub fn import_document(
    db: &TwilightDb,
    id: &str,
    name: &str,
    doc: &Value,
) -> DbResult<(usize, usize)> {
    let entries = doc["entries"]
        .as_array()
        .filter(|v| v.len() <= 20_000)
        .ok_or_else(|| DbError::invalid_arg("导入条目无效"))?;
    db.write(|tx|{target(tx,id,name)?;let now=now_epoch_ms();let mut known={let mut s=tx.prepare("SELECT track_id FROM playlist_items WHERE playlist_id=?1")?;s.query_map([id],|r|r.get(0))?.collect::<rusqlite::Result<HashSet<String>>>()?};
 let mut pos:i64=tx.query_row("SELECT coalesce(max(position),-1)+1 FROM playlist_items WHERE playlist_id=?1",[id],|r|r.get(0))?;let mut added=0;let mut missing=0;
 for entry in entries{
 let path=normalize_portable_library_path(entry["path"].as_str().unwrap_or(""));if path.is_empty()||path.contains('\0'){missing+=1;continue;}
 let mut track:Option<String>=tx.query_row("SELECT id FROM tracks WHERE portable_path=?1 ORDER BY rowid_seq DESC LIMIT 1",[&path],|r|r.get(0)).optional()?;
 if track.is_none() && !path.starts_with('/') && path.as_bytes().get(1)!=Some(&b':'){
    let prefix=reverse_playlist_path(&format!("/{path}"));let upper=format!("{}0",&prefix[..prefix.len()-1]);
    let rows={let mut s=tx.prepare("SELECT id FROM tracks WHERE portable_path_rev>=?1 AND portable_path_rev<?2 ORDER BY rowid_seq DESC LIMIT 2")?;s.query_map(params![prefix,upper],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?};
    if rows.len()==1{track=rows.into_iter().next();}
 }
 let Some(tid)=track else{missing+=1;continue};if !known.insert(tid.clone()){continue}
 let t=library::get_track_by_id_conn(tx,&tid)?.ok_or_else(||DbError::invalid_arg("匹配的歌曲已变化"))?;let dto=crate::music_search::track_data(tx,&t)?;
 tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![id,pos,uuid::Uuid::new_v4().to_string(),t.id,t.source,t.portable_path,reverse_playlist_path(&t.portable_path),dto.to_string(),now])?;added+=1;pos+=1;
 }if added>0{tx.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",params![id,now])?;bump_browse_revision_tx(tx,"playlists",now)?;}Ok((added,missing))})
}
pub fn export_page(
    db: &TwilightDb,
    view: &playlist_view::PlaylistSnapshot,
    offset: usize,
) -> DbResult<Value> {
    let end = (offset + 200).min(view.entry_ids.len());
    if offset >= end {
        return Ok(json!([]));
    }
    let rows = playlist_view::read_playlist_rows(db, view, offset..end)?;
    let mut out = vec![];
    for (_, row) in rows {
        let q = row.queue_item()?;
        let t: Value = serde_json::from_str(q.snapshot_json.as_deref().unwrap_or("{}"))?;
        out.push(json!({
            "id": t["id"],
            "title": t["title"],
            "artist": t["artist"],
            "album": t["album"],
            "source": t["source"],
            "filePath": t["filePath"],
            "duration": t["duration"]
        }));
    }
    Ok(out.into())
}
/// Only missing local definitions (not unregistered online tracks and not still-indexed
/// local IDs) are eligible for the user's explicit repair-directory grant.
pub fn missing(db:&TwilightDb,id:&str,name:&str)->DbResult<Vec<Value>>{
 db.read(|c|{target(c,id,name)?;let mut q=c.prepare("SELECT i.track_id,i.snapshot_json FROM playlist_items i WHERE playlist_id=?1 AND source='local' AND i.snapshot_json IS NOT NULL AND NOT EXISTS(SELECT 1 FROM tracks WHERE id=i.track_id) ORDER BY i.position")?;
 let mut seen=HashSet::new();let mut out=vec![];for row in q.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?{let(k,s)=row?;if seen.insert(k.clone()){let mut v:Value=serde_json::from_str(&s)?;v["id"]=k.into();out.push(v);}}Ok(out)})
}
/// A disposable scratch library supplies candidates. The real library is never scanned or
/// populated by this action. Each candidate can repair at most one missing definition.
pub fn resolve_missing(scratch:&TwilightDb,missing:&[Value])->DbResult<(Vec<(String,Value)>,usize,usize)>{
 use std::collections::HashMap;
 let base=|s:&str|s.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
 let key=|s:&str|s.trim().to_lowercase();
 let path=|s:&str|normalize_portable_library_path(s).to_lowercase();
 scratch.read(|c|{let mut q=c.prepare("SELECT id,portable_path,title,artist,duration FROM tracks ORDER BY rowid_seq")?;
 let mut names=HashMap::<String,Vec<String>>::new();let mut titles=HashMap::<(String,String),Vec<(String,f64)>>::new();let mut paths=HashSet::new();
 for r in q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,f64>(4)?)))?{let(id,p,t,a,n)=r?;names.entry(base(&p)).or_default().push(id.clone());titles.entry((key(&t),key(&a))).or_default().push((id,n));paths.insert(path(&p));}
 let mut used=HashSet::<String>::new();let mut results=vec![];let(mut unres,mut amb)=(0,0);
 for old in missing{let oldpath=old["filePath"].as_str().unwrap_or("");if paths.contains(&path(oldpath)){continue}
 let f=base(if oldpath.is_empty(){old["fileName"].as_str().unwrap_or("")}else{oldpath});
 let byname=names.get(&f).into_iter().flatten().filter(|id|!used.contains(*id)).take(2).collect::<Vec<_>>();
 let meta=(key(old["title"].as_str().unwrap_or("")),key(old["artist"].as_str().unwrap_or("")));let duration=old["duration"].as_f64().unwrap_or(0.);
 let bymeta=titles.get(&meta).into_iter().flatten().filter(|(id,d)|!used.contains(id)&&(*d-duration).abs()<=2.).map(|(id,_)|id).take(2).collect::<Vec<_>>();
 let m=if byname.len()==1{&byname}else{&bymeta};if m.len()==1{let id=m[0];let t=library::get_track_by_id_conn(c,id)?.ok_or_else(||DbError::NotFound("修复候选已变化".into()))?;used.insert(id.clone());results.push((old["id"].as_str().unwrap_or("").into(),crate::music_search::track_data(c,&t)?));}else if m.len()>1||byname.len()>1{amb+=1;}else{unres+=1;}
 }Ok((results,unres,amb))})
}
pub fn commit_repair(db:&TwilightDb,id:&str,name:&str,missing:&[Value],replacements:&[(String,Value)])->DbResult<usize>{
 let now=now_epoch_ms();db.write(|tx|{target(tx,id,name)?;for v in missing{if tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1)",[v["id"].as_str().unwrap_or("")],|r|r.get::<_,bool>(0))?{return Err(DbError::invalid_arg("曲库在修复期间发生变化，请重新检查缺失文件"))}}
 let map=replacements.iter().map(|(a,b)|(a.as_str(),b)).collect::<std::collections::HashMap<_,_>>();let mut n=0;let mut seen=HashSet::<String>::new();let mut pos=0;
 let rows={let mut q=tx.prepare("SELECT entry_id,track_id,position FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?;q.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?};
 if !rows.iter().any(|(_,k,_)|map.contains_key(k.as_str())){return Ok(0)}
 for(e,k,p)in rows{let replacement=map.get(k.as_str());let newk=replacement.and_then(|s|s["id"].as_str()).unwrap_or(&k);
  if !seen.insert(newk.to_string()){tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",params![id,e])?;continue}
  if let Some(t)=replacement{let path=normalize_portable_library_path(t["filePath"].as_str().unwrap_or(""));tx.execute("UPDATE playlist_items SET position=?3,track_id=?4,source='local',portable_path=?5,portable_path_rev=?6,snapshot_json=?7 WHERE playlist_id=?1 AND entry_id=?2",params![id,e,pos,newk,path,reverse_playlist_path(&path),t.to_string()])?;n+=1;}else if pos!=p{tx.execute("UPDATE playlist_items SET position=?3 WHERE playlist_id=?1 AND entry_id=?2",params![id,e,pos])?;}pos+=1;
 }
 tx.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",params![id,now])?;bump_browse_revision_tx(tx,"playlists",now)?;Ok(n)})
}

// =========================================================================
// M1c Unified Playlist Export Rows (manual / imported / aggregate)
// =========================================================================

/// Normalized playlist track row produced by [`export_playlist_rows`] for M3U/M3U8/PLS/XSPF/CSV export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTrackRow {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: f64,
    pub file_path: String,
    pub source: String,
}

fn non_empty_str(candidates: &[Option<&str>]) -> String {
    for s in candidates.iter().flatten() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

fn json_str<'a>(val: &'a Value, key: &str) -> Option<&'a str> {
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn json_first_location(val: &Value) -> Option<&str> {
    val.get("locations")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
        })
}

fn json_duration(val: &Value) -> Option<f64> {
    for key in ["duration", "durationSec", "durationSeconds"] {
        if let Some(d) = val.get(key).and_then(Value::as_f64)
            && d.is_finite()
            && d >= 0.0
        {
            return Some(d);
        }
    }
    None
}

fn pick_duration(candidates: &[Option<f64>]) -> f64 {
    for c in candidates {
        if let Some(d) = c
            && d.is_finite()
            && *d > 0.0
        {
            return *d;
        }
    }
    0.0
}

fn parse_json_opt(raw: Option<&str>) -> Value {
    raw.and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or(Value::Null)
}

fn load_playlist_header_conn(conn: &Connection, id: &str) -> DbResult<PlaylistRecord> {
    conn.query_row(
        "SELECT id, name, kind, description, cover_ref, is_favorites_backing,
                aggregate_rule_json, external_source_path, revision,
                (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = p.id),
                updated_at, metadata_json
         FROM playlists p
         WHERE id = ?1",
        [id],
        |r| {
            Ok(PlaylistRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                description: r.get(3)?,
                cover_ref: r.get(4)?,
                is_favorites_backing: r.get(5)?,
                aggregate_rule_json: r.get(6)?,
                external_source_path: r.get(7)?,
                revision: r.get(8)?,
                item_count: r.get(9)?,
                updated_at: r.get(10)?,
                metadata_json: r.get(11)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| DbError::NotFound("歌单已被删除".into()))
}

/// Ordinary playlist download uses the same ordered membership as the source
/// document command: local recordings first, then saved provider snapshots.
/// Missing local-only tracks are repairable but are not part of the document.
pub fn manual_playlist_document_rows(db: &TwilightDb, id: &str, name: &str) -> DbResult<Vec<ExportTrackRow>> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        target(&tx, id, name)?;
        let resolution = crate::manual_resolution::resolve_for_document(&tx, id)?;
        let mut stmt = tx.prepare(
            "SELECT i.entry_id,i.source,i.snapshot_json,t.title,t.artist,t.album,t.duration,
                    COALESCE(json_extract(e.source_payload_json,'$.filePath'),t.portable_path)
             FROM playlist_items i LEFT JOIN tracks t ON t.id=i.track_id AND t.source='local'
             LEFT JOIN track_ext e ON e.track_id=t.id
             WHERE i.playlist_id=?1 ORDER BY i.position",
        )?;
        let mut items = stmt.query([id])?;
        let mut out = Vec::new();
        while let Some(row) = items.next()? {
            let entry: String = row.get(0)?;
            if let Some(track_id) = resolution.as_ref().and_then(|r| r.replacements.get(&entry))
                && let Some(track) = library::get_track_by_id_conn(&tx, track_id)?
            {
                let source_path: Option<String> = tx.query_row(
                    "SELECT json_extract(source_payload_json,'$.filePath') FROM track_ext WHERE track_id=?1",
                    [track_id], |row| row.get(0),
                ).optional()?.flatten();
                out.push(ExportTrackRow {
                    title: track.title,
                    artist: track.artist,
                    album: track.album,
                    duration_sec: track.duration,
                    file_path: source_path.unwrap_or(track.portable_path),
                    source: track.source,
                });
            } else if let Some(title) = row.get::<_, Option<String>>(3)? {
                out.push(ExportTrackRow {
                    title,
                    artist: row.get(4)?,
                    album: row.get(5)?,
                    duration_sec: row.get(6)?,
                    file_path: row.get(7)?,
                    source: "local".into(),
                });
            } else if let Some(raw) = row.get::<_, Option<String>>(2)? {
                let snap: Value = serde_json::from_str(&raw)?;
                let source: String = row.get(1)?;
                if !snap.is_object() || matches!(source.as_str(), "" | "local") {
                    continue;
                }
                let field = |key| snap.get(key).and_then(Value::as_str);
                let file_path = field("filePath").unwrap_or_default();
                let file_name = field("fileName").unwrap_or_else(|| {
                    file_path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty())
                        .or_else(|| field("id")).unwrap_or_default()
                });
                out.push(ExportTrackRow {
                    title: field("title").unwrap_or(file_name).into(),
                    artist: field("artist").unwrap_or("未知艺术家").into(),
                    album: field("album").unwrap_or("未知专辑").into(),
                    duration_sec: snap["duration"].as_f64().unwrap_or_default(),
                    file_path: file_path.into(),
                    source,
                });
            }
        }
        drop(items);
        drop(stmt);
        tx.commit()?;
        Ok(out)
    })
}

/// Exports ordered track rows across `manual`, `imported`, and `aggregate` playlists.
/// Returns `(playlist_name, rows)`.
pub fn export_playlist_rows(
    db: &TwilightDb,
    playlist_id: &str,
) -> DbResult<(String, Vec<ExportTrackRow>)> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let header = load_playlist_header_conn(&tx, playlist_id)?;
        let playlist_name = header.name.clone();

        let rows = match header.kind.as_str() {
            "aggregate" => {
                let library_revision = get_browse_revision_conn(&tx, "library")?;
                let metadata_revision = get_browse_revision_conn(&tx, "metadata")?;
                let has_provider_rows: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id = ?1 AND source NOT IN ('', 'local', 'playlist-import'))",
                    [playlist_id],
                    |r| r.get(0),
                )?;
                let ids: Vec<String> = {
                    let mut stmt = tx.prepare(
                        "SELECT entry_id FROM playlist_items WHERE playlist_id = ?1 ORDER BY position ASC",
                    )?;
                    stmt.query_map([playlist_id], |r| r.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let mut snapshot = playlist_view::PlaylistSnapshot {
                    playlist: header,
                    library_revision,
                    metadata_revision,
                    entry_ids: ids.into(),
                    total_duration: 0.0,
                    manual_resolution: None,
                    aggregate: None,
                    has_provider_rows,
                };
                crate::aggregate_view::project(
                    &tx,
                    &mut snapshot,
                    &playlist_view::PlaylistQuery::default(),
                )?;
                let mut out = Vec::with_capacity(snapshot.entry_ids.len());
                for start in (0..snapshot.entry_ids.len()).step_by(200) {
                    for (_, row) in playlist_view::read_rows_conn(&tx, &snapshot, start..start + 200)?
                    {
                        let snap = parse_json_opt(row.item.snapshot_json.as_deref());
                        let source = non_empty_str(&[
                            row.track.as_ref().map(|t| t.source.as_str()),
                            Some(row.item.source.as_str()),
                            json_str(&snap, "source"),
                            Some("local"),
                        ]);
                        let live_local = if source == "local" {
                            if row.track.is_some() {
                                row.track.clone()
                            } else {
                                library::get_track_by_id_conn(&tx, &row.item.track_id)?
                                    .filter(|t| t.source == "local")
                            }
                        } else {
                            None
                        };
                        let title = non_empty_str(&[
                            live_local.as_ref().map(|t| t.title.as_str()),
                            json_str(&snap, "title"),
                        ]);
                        let artist = non_empty_str(&[
                            live_local.as_ref().map(|t| t.artist.as_str()),
                            json_str(&snap, "artist"),
                        ]);
                        let album = non_empty_str(&[
                            live_local.as_ref().map(|t| t.album.as_str()),
                            json_str(&snap, "album"),
                        ]);
                        let duration_sec = pick_duration(&[
                            live_local.as_ref().map(|t| t.duration),
                            json_duration(&snap),
                        ]);
                        let file_path = non_empty_str(&[
                            live_local.as_ref().map(|t| t.portable_path.as_str()),
                            Some(row.item.portable_path.as_str()),
                            json_str(&snap, "filePath"),
                        ]);
                        out.push(ExportTrackRow {
                            title,
                            artist,
                            album,
                            duration_sec,
                            file_path,
                            source,
                        });
                    }
                }
                out
            }
            "imported" => {
                let mut stmt = tx.prepare(
                    "SELECT i.track_id, i.source, i.portable_path, i.snapshot_json, i.external_entry_json
                     FROM playlist_items i
                     WHERE i.playlist_id = ?1
                     ORDER BY i.position ASC",
                )?;
                let raw_rows = stmt
                    .query_map([playlist_id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(stmt);

                let mut out = Vec::with_capacity(raw_rows.len());
                for (track_id, item_source, item_path, snap_raw, ext_raw) in raw_rows {
                    let snap = parse_json_opt(snap_raw.as_deref());
                    let ext = parse_json_opt(ext_raw.as_deref());
                    let res = &ext["resolution"];
                    let res_state = res["state"].as_str().unwrap_or("");
                    let res_snap = if res["trackSnapshot"].is_object() {
                        &res["trackSnapshot"]
                    } else if res["track"].is_object() {
                        &res["track"]
                    } else {
                        &Value::Null
                    };
                    let orig = if ext["original"].is_object() {
                        &ext["original"]
                    } else if ext["raw"].is_object() {
                        &ext["raw"]
                    } else {
                        &Value::Null
                    };

                    let live_local = if res_state == "local" {
                        let resolved_id = non_empty_str(&[
                            json_str(res, "trackId"),
                            json_str(res_snap, "id"),
                            Some(track_id.as_str()),
                        ]);
                        if !resolved_id.is_empty() {
                            library::get_track_by_id_conn(&tx, &resolved_id)?
                                .filter(|t| t.source == "local")
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    let title = non_empty_str(&[
                        live_local.as_ref().map(|t| t.title.as_str()),
                        json_str(res_snap, "title"),
                        json_str(&snap, "title"),
                        json_str(orig, "title"),
                    ]);
                    let artist = non_empty_str(&[
                        live_local.as_ref().map(|t| t.artist.as_str()),
                        json_str(res_snap, "artist"),
                        json_str(&snap, "artist"),
                        json_str(orig, "artist"),
                    ]);
                    let album = non_empty_str(&[
                        live_local.as_ref().map(|t| t.album.as_str()),
                        json_str(res_snap, "album"),
                        json_str(&snap, "album"),
                        json_str(orig, "album"),
                    ]);
                    let duration_sec = pick_duration(&[
                        live_local.as_ref().map(|t| t.duration),
                        json_duration(res_snap),
                        json_duration(&snap),
                        json_duration(orig),
                    ]);
                    let file_path = non_empty_str(&[
                        live_local.as_ref().map(|t| t.portable_path.as_str()),
                        json_str(res_snap, "filePath"),
                        Some(item_path.as_str()),
                        json_str(&snap, "filePath"),
                        json_str(orig, "filePath"),
                        json_first_location(orig),
                    ]);
                    let source = if live_local.is_some() || res_state == "local" {
                        "local".to_string()
                    } else {
                        non_empty_str(&[
                            json_str(res_snap, "source"),
                            json_str(res, "providerId"),
                            json_str(&snap, "source"),
                            Some(item_source.as_str()),
                            Some("playlist-import"),
                        ])
                    };

                    out.push(ExportTrackRow {
                        title,
                        artist,
                        album,
                        duration_sec,
                        file_path,
                        source,
                    });
                }
                out
            }
            _ => {
                // Manual (and default fallback): ordered playlist_items LEFT JOIN tracks + snapshot fallback.
                let mut stmt = tx.prepare(
                    "SELECT
                        i.source,
                        i.portable_path,
                        i.snapshot_json,
                        t.title,
                        t.artist,
                        t.album,
                        t.duration,
                        t.portable_path,
                        t.source
                     FROM playlist_items i
                     LEFT JOIN tracks t
                       ON t.id = i.track_id
                      AND t.source = i.source
                      AND (i.portable_path = '' OR t.portable_path = i.portable_path)
                     WHERE i.playlist_id = ?1
                     ORDER BY i.position ASC",
                )?;
                let rows = stmt
                    .query_map([playlist_id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, Option<f64>>(6)?,
                            r.get::<_, Option<String>>(7)?,
                            r.get::<_, Option<String>>(8)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(stmt);

                let mut out = Vec::with_capacity(rows.len());
                for (
                    item_source,
                    item_path,
                    snap_raw,
                    live_title,
                    live_artist,
                    live_album,
                    live_duration,
                    live_path,
                    live_source,
                ) in rows
                {
                    let snap = parse_json_opt(snap_raw.as_deref());
                    let title = non_empty_str(&[live_title.as_deref(), json_str(&snap, "title")]);
                    let artist =
                        non_empty_str(&[live_artist.as_deref(), json_str(&snap, "artist")]);
                    let album = non_empty_str(&[live_album.as_deref(), json_str(&snap, "album")]);
                    let duration_sec = pick_duration(&[live_duration, json_duration(&snap)]);
                    let file_path = non_empty_str(&[
                        live_path.as_deref(),
                        Some(item_path.as_str()),
                        json_str(&snap, "filePath"),
                    ]);
                    let source = non_empty_str(&[
                        live_source.as_deref(),
                        Some(item_source.as_str()),
                        json_str(&snap, "source"),
                        Some("local"),
                    ]);
                    out.push(ExportTrackRow {
                        title,
                        artist,
                        album,
                        duration_sec,
                        file_path,
                        source,
                    });
                }
                out
            }
        };

        tx.commit()?;
        Ok((playlist_name, rows))
    })
}

// =========================================================================
// M1c 4-Tier `playlists.repair` DB Engine (manual & imported playlists)
// =========================================================================

/// Matching tier that uniquely resolved a missing playlist entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairMatchReason {
    ExactFilename,
    TitleArtistDuration,
    FileStemDuration,
    FuzzyMetadata,
}

/// A missing local or unresolved imported playlist entry eligible for folder repair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingPlaylistEntry {
    pub entry_id: String,
    pub track_id: String,
    pub portable_path: String,
    pub file_name: String,
    pub title: String,
    pub artist: String,
    pub duration_sec: f64,
    pub is_imported: bool,
}

/// One uniquely matched relocation ready to commit atomically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRepairRelocation {
    pub entry_id: String,
    pub old_track_id: String,
    pub from_path: String,
    pub to_track_id: String,
    pub to_path: String,
    pub title: String,
    pub artist: String,
    pub match_reason: RepairMatchReason,
    pub replacement_json: String,
}

/// An ambiguous or unresolved missing playlist entry (preserved intact on commit).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRepairIssue {
    pub entry_id: String,
    pub old_track_id: String,
    pub from_path: String,
    pub title: String,
    pub artist: String,
    pub candidate_count: usize,
}

/// Revision-fenced repair preview & commit plan for a single playlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRepairPlan {
    pub playlist_id: String,
    pub playlist_name: String,
    pub playlist_kind: String,
    pub playlist_revision: i64,
    pub folder_path: String,
    pub scanned_files: usize,
    pub missing_count: usize,
    pub relocations: Vec<PlaylistRepairRelocation>,
    pub ambiguous: Vec<PlaylistRepairIssue>,
    pub unresolved: Vec<PlaylistRepairIssue>,
}

/// Summary of a playlist that currently contains missing local entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairablePlaylistSummary {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub revision: i64,
    pub missing_count: usize,
}

fn file_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("").trim()
}

fn file_stem_lower(filename_lower: &str) -> &str {
    match filename_lower.rfind('.') {
        Some(idx) if idx > 0 => &filename_lower[..idx],
        _ => filename_lower,
    }
}

fn is_metadata_placeholder(norm: &str) -> bool {
    matches!(
        norm,
        "" | "unknown"
            | "unknown artist"
            | "unknown album"
            | "未知"
            | "未知艺术家"
            | "未知歌手"
            | "未知专辑"
    )
}

fn strip_punct_norm(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_space = false;
    for ch in raw.nfkc() {
        if matches!(ch, '\'' | '’' | '`') {
            continue;
        }
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else if !out.is_empty() {
            pending_space = true;
        }
    }
    out
}

fn extract_artist_tokens(raw: &str) -> Vec<String> {
    let nfkc: String = raw.nfkc().collect();
    let lower = nfkc.to_lowercase();
    let mut normalized = lower;
    for sep in [" featuring ", " feat. ", " feat ", " ft. ", " ft "] {
        normalized = normalized.replace(sep, "\x1f");
    }
    let mut tokens = Vec::new();
    for piece in normalized.split(['/', ',', '&', '、', ';', '，', '；', '＆', '\x1f']) {
        let tok = strip_punct_norm(piece);
        if !is_metadata_placeholder(&tok) && !tokens.contains(&tok) {
            tokens.push(tok);
        }
    }
    tokens
}

fn duration_within(old_dur: f64, cand_dur: f64, tolerance: f64) -> bool {
    if !old_dur.is_finite() || old_dur <= 0.0 {
        return true;
    }
    cand_dur.is_finite() && (cand_dur - old_dur).abs() <= tolerance
}

fn collect_missing_entries_conn(
    conn: &Connection,
    playlist_id: &str,
    check_disk: bool,
) -> DbResult<(String, String, i64, Vec<MissingPlaylistEntry>)> {
    let header: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT name, kind, revision FROM playlists WHERE id = ?1",
            [playlist_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (name, kind, revision) =
        header.ok_or_else(|| DbError::NotFound("歌单已被删除".into()))?;
    if kind != "manual" && kind != "imported" {
        return Err(DbError::invalid_arg(
            "仅手动歌单或外部导入歌单支持修复缺失歌曲",
        ));
    }

    let mut stmt = conn.prepare(
        "SELECT
            i.entry_id,
            i.track_id,
            i.source,
            i.portable_path,
            i.snapshot_json,
            i.external_entry_json,
            t.id,
            t.title,
            t.artist,
            t.duration,
            t.portable_path,
            f.missing_since
         FROM playlist_items i
         LEFT JOIN tracks t ON t.id = i.track_id
         LEFT JOIN physical_files f ON f.file_key = t.file_key
         WHERE i.playlist_id = ?1
         ORDER BY i.position ASC",
    )?;
    let rows = stmt
        .query_map([playlist_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<f64>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<i64>>(11)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);

    let is_imported = kind == "imported";
    let mut missing = Vec::new();
    for (
        entry_id,
        track_id,
        item_source,
        item_path,
        snap_raw,
        ext_raw,
        live_id,
        live_title,
        live_artist,
        live_duration,
        live_path,
        missing_since,
    ) in rows
    {
        let snap = parse_json_opt(snap_raw.as_deref());
        if !is_imported {
            if item_source != "local" {
                continue;
            }
            let portable_path = normalize_portable_library_path(&non_empty_str(&[
                Some(item_path.as_str()),
                live_path.as_deref(),
                json_str(&snap, "filePath"),
            ]));
            let disk_missing =
                check_disk && !portable_path.is_empty() && !Path::new(&portable_path).is_file();
            let is_missing = if check_disk && !portable_path.is_empty() {
                disk_missing
            } else {
                live_id.is_none() || missing_since.is_some()
            };
            if !is_missing {
                continue;
            }
            let file_name = non_empty_str(&[
                Some(file_basename(&portable_path)),
                json_str(&snap, "fileName"),
            ]);
            let title = non_empty_str(&[live_title.as_deref(), json_str(&snap, "title")]);
            let artist = non_empty_str(&[live_artist.as_deref(), json_str(&snap, "artist")]);
            let duration_sec = pick_duration(&[live_duration, json_duration(&snap)]);
            missing.push(MissingPlaylistEntry {
                entry_id,
                track_id,
                portable_path,
                file_name,
                title,
                artist,
                duration_sec,
                is_imported: false,
            });
        } else {
            let ext = parse_json_opt(ext_raw.as_deref());
            let res = &ext["resolution"];
            let res_state = res["state"].as_str().unwrap_or("");
            let res_snap = if res["trackSnapshot"].is_object() {
                &res["trackSnapshot"]
            } else if res["track"].is_object() {
                &res["track"]
            } else {
                &Value::Null
            };
            let orig = if ext["original"].is_object() {
                &ext["original"]
            } else if ext["raw"].is_object() {
                &ext["raw"]
            } else {
                &Value::Null
            };

            let portable_path = normalize_portable_library_path(&non_empty_str(&[
                Some(item_path.as_str()),
                live_path.as_deref(),
                json_str(res_snap, "filePath"),
                json_str(&snap, "filePath"),
                json_str(orig, "filePath"),
                json_first_location(orig),
            ]));

            let is_missing = if res_state == "missing" {
                true
            } else if res_state == "local" || (ext.is_null() && item_source == "local") {
                let resolved_id = non_empty_str(&[
                    json_str(res, "trackId"),
                    json_str(res_snap, "id"),
                    Some(track_id.as_str()),
                ]);
                let resolved_exists = if resolved_id == track_id {
                    live_id.is_some()
                } else if resolved_id.is_empty() {
                    false
                } else {
                    conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
                        [&resolved_id],
                        |r| r.get::<_, bool>(0),
                    )?
                };
                let disk_missing =
                    check_disk && !portable_path.is_empty() && !Path::new(&portable_path).is_file();
                if check_disk && !portable_path.is_empty() {
                    disk_missing
                } else {
                    !resolved_exists || missing_since.is_some()
                }
            } else {
                false
            };

            if !is_missing {
                continue;
            }

            let file_name = non_empty_str(&[
                Some(file_basename(&portable_path)),
                json_str(res_snap, "fileName"),
                json_str(&snap, "fileName"),
                json_str(orig, "fileName"),
            ]);
            let title = non_empty_str(&[
                live_title.as_deref(),
                json_str(res_snap, "title"),
                json_str(&snap, "title"),
                json_str(orig, "title"),
            ]);
            let artist = non_empty_str(&[
                live_artist.as_deref(),
                json_str(res_snap, "artist"),
                json_str(&snap, "artist"),
                json_str(orig, "artist"),
            ]);
            let duration_sec = pick_duration(&[
                live_duration,
                json_duration(res_snap),
                json_duration(&snap),
                json_duration(orig),
            ]);

            missing.push(MissingPlaylistEntry {
                entry_id,
                track_id,
                portable_path,
                file_name,
                title,
                artist,
                duration_sec,
                is_imported: true,
            });
        }
    }

    Ok((name, kind, revision, missing))
}

/// Collects missing local or unresolved imported entries for `playlist_id`.
/// Returns `(playlist_name, playlist_kind, playlist_revision, missing_entries)`.
pub fn collect_missing_entries(
    db: &TwilightDb,
    playlist_id: &str,
    check_disk: bool,
) -> DbResult<(String, String, i64, Vec<MissingPlaylistEntry>)> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let res = collect_missing_entries_conn(&tx, playlist_id, check_disk)?;
        tx.commit()?;
        Ok(res)
    })
}

/// Lists all `manual` and `imported` playlists that currently contain at least one missing entry.
pub fn list_playlists_with_missing_entries(
    db: &TwilightDb,
    check_disk: bool,
) -> DbResult<Vec<RepairablePlaylistSummary>> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM playlists
                 WHERE kind IN ('manual', 'imported')
                 ORDER BY updated_at DESC, id ASC",
            )?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut out = Vec::new();
        for id in ids {
            let (name, kind, revision, missing) =
                collect_missing_entries_conn(&tx, &id, check_disk)?;
            if !missing.is_empty() {
                out.push(RepairablePlaylistSummary {
                    id,
                    name,
                    kind,
                    revision,
                    missing_count: missing.len(),
                });
            }
        }
        tx.commit()?;
        Ok(out)
    })
}

struct ScratchCandidate {
    id: String,
    norm_path: String,
    duration: f64,
    artist_punct_norm: String,
    artist_tokens: Vec<String>,
}

/// Matches `missing` playlist entries against an isolated scratch `TwilightDb` scanned from
/// `folder_path` using the 4-tier deterministic heuristic:
/// 1. Exact case-insensitive filename (with `<= 2.0s` duration disambiguation on collision)
/// 2. Exact NFKC-normalized title + artist + duration (`<= 2.0s`)
/// 3. Lowercase file stem + duration (`<= 3.0s`)
/// 4. Punctuation-normalized title + artist token overlap + duration (`<= 8.0s`)
///
/// Enforces strict 1-to-1 candidate consumption, rejects ambiguous matches without falling
/// through, and preserves all unresolved entries.
#[allow(clippy::too_many_arguments)]
pub fn resolve_repair_plan(
    scratch: &TwilightDb,
    playlist_id: &str,
    name: &str,
    kind: &str,
    revision: i64,
    folder_path: &str,
    missing: &[MissingPlaylistEntry],
) -> DbResult<PlaylistRepairPlan> {
    scratch.read(|conn| {
        let mut stmt = conn
            .prepare("SELECT id, portable_path, title, artist, duration FROM tracks ORDER BY rowid_seq ASC")?;
        let raw_rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, f64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);

        let scanned_files = raw_rows.len();
        let mut candidates: Vec<ScratchCandidate> = Vec::with_capacity(scanned_files);
        let mut by_filename: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_stem: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_meta: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut by_title_punct: HashMap<String, Vec<usize>> = HashMap::new();

        for (id, portable_path, title, artist, duration) in raw_rows {
            let idx = candidates.len();
            let norm_path = normalize_portable_library_path(&portable_path);
            let fname_lower = file_basename(&portable_path).to_lowercase();
            let stem_lower = file_stem_lower(&fname_lower).to_string();
            let title_norm = normalize_logical_track_text(Some(&title));
            let artist_norm = normalize_logical_track_text(Some(&artist));
            let title_punct = strip_punct_norm(&title);
            let artist_punct = strip_punct_norm(&artist);
            let artist_tokens = extract_artist_tokens(&artist);

            if !fname_lower.is_empty() {
                by_filename.entry(fname_lower).or_default().push(idx);
            }
            if !stem_lower.is_empty() {
                by_stem.entry(stem_lower).or_default().push(idx);
            }
            if !is_metadata_placeholder(&title_norm) && !is_metadata_placeholder(&artist_norm) {
                by_meta
                    .entry((title_norm, artist_norm))
                    .or_default()
                    .push(idx);
            }
            if !is_metadata_placeholder(&title_punct) {
                by_title_punct.entry(title_punct).or_default().push(idx);
            }

            candidates.push(ScratchCandidate {
                id,
                norm_path,
                duration,
                artist_punct_norm: artist_punct,
                artist_tokens,
            });
        }

        let mut used: HashSet<String> = HashSet::new();
        let mut relocations = Vec::new();
        let mut ambiguous = Vec::new();
        let mut unresolved = Vec::new();

        for old in missing {
            let old_norm_path = normalize_portable_library_path(&old.portable_path);
            let allow_in_place =
                old.is_imported && (old.track_id.is_empty() || old.track_id == old.entry_id);
            let is_eligible = |i: usize, used: &HashSet<String>| {
                !used.contains(&candidates[i].id)
                    && (old_norm_path.is_empty()
                        || allow_in_place
                        || candidates[i].norm_path != old_norm_path)
            };
            let old_file_raw = if !old.portable_path.is_empty() {
                file_basename(&old.portable_path)
            } else {
                old.file_name.trim()
            };
            let fname_lower = old_file_raw.to_lowercase();
            let stem_lower = file_stem_lower(&fname_lower).to_string();

            let mut matched: Option<(usize, RepairMatchReason)> = None;
            let mut ambiguous_count: Option<usize> = None;

            // Tier 1: Exact case-insensitive filename (disambiguate by <= 2.0s duration if > 1).
            if !fname_lower.is_empty()
                && let Some(idxs) = by_filename.get(&fname_lower)
            {
                let avail: Vec<usize> = idxs
                    .iter()
                    .copied()
                    .filter(|&i| is_eligible(i, &used))
                    .collect();
                if avail.len() == 1 {
                    matched = Some((avail[0], RepairMatchReason::ExactFilename));
                } else if avail.len() > 1 {
                    let disamb: Vec<usize> = if old.duration_sec.is_finite() && old.duration_sec > 0.0
                    {
                        avail
                            .iter()
                            .copied()
                            .filter(|&i| {
                                duration_within(old.duration_sec, candidates[i].duration, 2.0)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if disamb.len() == 1 {
                        matched = Some((disamb[0], RepairMatchReason::ExactFilename));
                    } else {
                        ambiguous_count = Some(if disamb.len() > 1 {
                            disamb.len()
                        } else {
                            avail.len()
                        });
                    }
                }
            }

            // Tier 2: Exact NFKC-normalized title + artist + duration <= 2.0s.
            if matched.is_none() && ambiguous_count.is_none() {
                let t_norm = normalize_logical_track_text(Some(&old.title));
                let a_norm = normalize_logical_track_text(Some(&old.artist));
                if !is_metadata_placeholder(&t_norm)
                    && !is_metadata_placeholder(&a_norm)
                    && let Some(idxs) = by_meta.get(&(t_norm, a_norm))
                {
                    let avail: Vec<usize> = idxs
                        .iter()
                        .copied()
                        .filter(|&i| {
                            is_eligible(i, &used)
                                && duration_within(old.duration_sec, candidates[i].duration, 2.0)
                        })
                        .collect();
                    if avail.len() == 1 {
                        matched = Some((avail[0], RepairMatchReason::TitleArtistDuration));
                    } else if avail.len() > 1 {
                        ambiguous_count = Some(avail.len());
                    }
                }
            }

            // Tier 3: Lowercase file stem + duration <= 3.0s (e.g. .wav -> .flac transcode).
            if matched.is_none()
                && ambiguous_count.is_none()
                && !stem_lower.is_empty()
                && let Some(idxs) = by_stem.get(&stem_lower)
            {
                let avail: Vec<usize> = idxs
                    .iter()
                    .copied()
                    .filter(|&i| {
                        is_eligible(i, &used)
                            && duration_within(old.duration_sec, candidates[i].duration, 3.0)
                    })
                    .collect();
                if avail.len() == 1 {
                    matched = Some((avail[0], RepairMatchReason::FileStemDuration));
                } else if avail.len() > 1 {
                    ambiguous_count = Some(avail.len());
                }
            }

            // Tier 4: Punctuation-normalized title + artist token overlap + duration <= 8.0s.
            if matched.is_none() && ambiguous_count.is_none() {
                let t_punct = strip_punct_norm(&old.title);
                if !is_metadata_placeholder(&t_punct)
                    && let Some(idxs) = by_title_punct.get(&t_punct)
                {
                    let old_artist_norm = strip_punct_norm(&old.artist);
                    let old_artist_tokens = extract_artist_tokens(&old.artist);
                    let avail: Vec<usize> = idxs
                        .iter()
                        .copied()
                        .filter(|&i| {
                            if !is_eligible(i, &used) {
                                return false;
                            }
                            let cand = &candidates[i];
                            if !duration_within(old.duration_sec, cand.duration, 8.0) {
                                return false;
                            }
                            if !old_artist_tokens.is_empty() {
                                if cand.artist_tokens.is_empty() {
                                    return false;
                                }
                                let token_overlap = old_artist_tokens
                                    .iter()
                                    .any(|t| cand.artist_tokens.contains(t));
                                let substr_overlap = !is_metadata_placeholder(&old_artist_norm)
                                    && !is_metadata_placeholder(&cand.artist_punct_norm)
                                    && (cand.artist_punct_norm.contains(&old_artist_norm)
                                        || old_artist_norm.contains(&cand.artist_punct_norm));
                                if !token_overlap && !substr_overlap {
                                    return false;
                                }
                            }
                            true
                        })
                        .collect();
                    if avail.len() == 1 {
                        matched = Some((avail[0], RepairMatchReason::FuzzyMetadata));
                    } else if avail.len() > 1 {
                        ambiguous_count = Some(avail.len());
                    }
                }
            }

            if let Some((cand_idx, reason)) = matched {
                let cand_id = candidates[cand_idx].id.clone();
                let track = library::get_track_by_id_conn(conn, &cand_id)?
                    .ok_or_else(|| DbError::NotFound("修复候选已变化".into()))?;
                let replacement_val = crate::music_search::track_data(conn, &track)?;
                used.insert(cand_id);
                relocations.push(PlaylistRepairRelocation {
                    entry_id: old.entry_id.clone(),
                    old_track_id: old.track_id.clone(),
                    from_path: old.portable_path.clone(),
                    to_track_id: track.id.clone(),
                    to_path: track.portable_path.clone(),
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    match_reason: reason,
                    replacement_json: replacement_val.to_string(),
                });
            } else if let Some(count) = ambiguous_count {
                ambiguous.push(PlaylistRepairIssue {
                    entry_id: old.entry_id.clone(),
                    old_track_id: old.track_id.clone(),
                    from_path: old.portable_path.clone(),
                    title: old.title.clone(),
                    artist: old.artist.clone(),
                    candidate_count: count,
                });
            } else {
                unresolved.push(PlaylistRepairIssue {
                    entry_id: old.entry_id.clone(),
                    old_track_id: old.track_id.clone(),
                    from_path: old.portable_path.clone(),
                    title: old.title.clone(),
                    artist: old.artist.clone(),
                    candidate_count: 0,
                });
            }
        }

        Ok(PlaylistRepairPlan {
            playlist_id: playlist_id.to_string(),
            playlist_name: name.to_string(),
            playlist_kind: kind.to_string(),
            playlist_revision: revision,
            folder_path: normalize_portable_library_path(folder_path),
            scanned_files,
            missing_count: missing.len(),
            relocations,
            ambiguous,
            unresolved,
        })
    })
}

/// Atomically commits a [`PlaylistRepairPlan`] into `playlists` / `playlist_items` with strict
/// optimistic CAS verification on `playlists.revision`. Preserves all unresolved and ambiguous
/// entries untouched, updates `external_entry_json.resolution` for `imported` playlists without
/// altering `raw`/`original`, and bumps `playlists.revision` + `browse_revisions("playlists")`.
pub fn commit_repair_plan(db: &TwilightDb, plan: &PlaylistRepairPlan) -> DbResult<usize> {
    let now = now_epoch_ms();
    db.write(|tx| {
        let header: Option<(String, i64)> = tx
            .query_row(
                "SELECT kind, revision FROM playlists WHERE id = ?1",
                [&plan.playlist_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (actual_kind, actual_revision) =
            header.ok_or_else(|| DbError::NotFound("歌单已被删除".into()))?;
        if actual_revision != plan.playlist_revision {
            return Err(DbError::StaleRevision {
                expected: plan.playlist_revision,
                actual: actual_revision,
            });
        }
        if actual_kind != plan.playlist_kind {
            return Err(DbError::invalid_arg("歌单类型已变化，请重新检查缺失文件"));
        }
        if plan.relocations.is_empty() {
            return Ok(0);
        }

        let by_entry: HashMap<&str, &PlaylistRepairRelocation> = plan
            .relocations
            .iter()
            .map(|r| (r.entry_id.as_str(), r))
            .collect();

        let mut repaired = 0usize;
        let mut mutated = false;
        if actual_kind == "imported" {
            let rows: Vec<(String, Option<String>)> = {
                let mut stmt = tx.prepare(
                    "SELECT entry_id, external_entry_json
                     FROM playlist_items
                     WHERE playlist_id = ?1
                     ORDER BY position ASC",
                )?;
                stmt.query_map([&plan.playlist_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for (entry_id, ext_raw) in rows {
                let Some(reloc) = by_entry.get(entry_id.as_str()) else {
                    continue;
                };
                let rep_val: Value = serde_json::from_str(&reloc.replacement_json)?;
                let new_path = normalize_portable_library_path(&reloc.to_path);
                let new_path_rev = reverse_playlist_path(&new_path);

                let mut ext_val: Value = ext_raw
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?
                    .unwrap_or_else(|| json!({}));
                if !ext_val.is_object() {
                    ext_val = json!({});
                }
                let next_entry_rev = ext_val
                    .get("revision")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
                    + 1;
                ext_val["revision"] = json!(next_entry_rev);
                ext_val["resolution"] = json!({
                    "state": "local",
                    "trackId": reloc.to_track_id,
                    "providerId": Value::Null,
                    "track": rep_val,
                    "trackSnapshot": rep_val,
                    "confidence": 1.0,
                    "reason": "repair_folder",
                });

                tx.execute(
                    "UPDATE playlist_items
                     SET track_id = ?3,
                         source = 'local',
                         portable_path = ?4,
                         portable_path_rev = ?5,
                         snapshot_json = ?6,
                         external_entry_json = ?7
                     WHERE playlist_id = ?1 AND entry_id = ?2",
                    params![
                        plan.playlist_id,
                        entry_id,
                        reloc.to_track_id,
                        new_path,
                        new_path_rev,
                        rep_val.to_string(),
                        ext_val.to_string(),
                    ],
                )?;
                repaired += 1;
                mutated = true;
            }
        } else {
            // Manual playlist: apply relocations, deduplicate colliding relocated track_ids,
            // never delete unresolved/untouched entries, and compact positions to 0..N-1.
            let rows: Vec<(String, String, i64)> = {
                let mut stmt = tx.prepare(
                    "SELECT entry_id, track_id, position
                     FROM playlist_items
                     WHERE playlist_id = ?1
                     ORDER BY position ASC",
                )?;
                stmt.query_map([&plan.playlist_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };

            let untouched_track_ids: HashSet<String> = rows
                .iter()
                .filter(|(eid, _, _)| !by_entry.contains_key(eid.as_str()))
                .map(|(_, tid, _)| tid.clone())
                .collect();
            let mut claimed_relocated: HashSet<String> = HashSet::new();
            let mut next_pos: i64 = 0;

            for (entry_id, _old_track_id, old_pos) in rows {
                if let Some(reloc) = by_entry.get(entry_id.as_str()) {
                    let is_dup = untouched_track_ids.contains(&reloc.to_track_id)
                        || !claimed_relocated.insert(reloc.to_track_id.clone());
                    if is_dup {
                        tx.execute(
                            "DELETE FROM playlist_items WHERE playlist_id = ?1 AND entry_id = ?2",
                            params![plan.playlist_id, entry_id],
                        )?;
                        mutated = true;
                        continue;
                    }
                    let rep_val: Value = serde_json::from_str(&reloc.replacement_json)?;
                    let new_path = normalize_portable_library_path(&reloc.to_path);
                    let new_path_rev = reverse_playlist_path(&new_path);
                    tx.execute(
                        "UPDATE playlist_items
                         SET position = ?3,
                             track_id = ?4,
                             source = 'local',
                             portable_path = ?5,
                             portable_path_rev = ?6,
                             snapshot_json = ?7
                         WHERE playlist_id = ?1 AND entry_id = ?2",
                        params![
                            plan.playlist_id,
                            entry_id,
                            next_pos,
                            reloc.to_track_id,
                            new_path,
                            new_path_rev,
                            rep_val.to_string(),
                        ],
                    )?;
                    repaired += 1;
                    mutated = true;
                    next_pos += 1;
                } else {
                    if next_pos != old_pos {
                        tx.execute(
                            "UPDATE playlist_items
                             SET position = ?3
                             WHERE playlist_id = ?1 AND entry_id = ?2",
                            params![plan.playlist_id, entry_id, next_pos],
                        )?;
                        mutated = true;
                    }
                    next_pos += 1;
                }
            }
        }

        if mutated {
            tx.execute(
                "UPDATE playlists SET revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                params![plan.playlist_id, now],
            )?;
            bump_browse_revision_tx(tx, "playlists", now)?;
        }

        Ok(repaired)
    })
}
