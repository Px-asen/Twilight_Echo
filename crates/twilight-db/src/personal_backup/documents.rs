use crate::{DbError, DbResult};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
pub(super) fn val(s: &str) -> DbResult<Value> {
    Ok(serde_json::from_str(s)?)
}
pub(super) fn list_rows(c: &Connection, sql: &str) -> DbResult<Vec<Value>> {
    let mut st = c.prepare(sql)?;
    let names: Vec<_> = st.column_names().into_iter().map(str::to_owned).collect();
    let mut rows = st.query([])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let mut v = Map::new();
        for (i, k) in names.iter().enumerate() {
            use rusqlite::types::ValueRef as V;
            v.insert(
                k.clone(),
                match r.get_ref(i)? {
                    V::Null => Value::Null,
                    V::Integer(n) => json!(n),
                    V::Real(n) => json!(n),
                    V::Text(t) => json!(std::str::from_utf8(t).map_err(DbError::invalid_arg)?),
                    V::Blob(_) => return Err(DbError::invalid_arg("备份记录含非便携二进制数据")),
                },
            );
        }
        out.push(v.into());
    }
    Ok(out)
}
fn field<'a>(v: &'a Value, k: &str) -> DbResult<&'a str> {
    v[k].as_str()
        .ok_or_else(|| DbError::invalid_arg(format!("缺少 {k}")))
}
pub(super) fn stamp(c: &Connection, ms: i64) -> DbResult<String> {
    Ok(c.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?1 / 1000.0,'unixepoch')",
        [ms],
        |r| r.get(0),
    )?)
}
fn ms(c: &Connection, v: &Value) -> DbResult<i64> {
    Ok(c.query_row(
        "SELECT CAST(ROUND((julianday(?1)-2440587.5)*86400000) AS INTEGER)",
        [v.as_str().ok_or_else(|| DbError::invalid_arg("日期无效"))?],
        |r| r.get(0),
    )?)
}
pub(super) fn queue_entries(
    c: &Connection,
    id: &str,
    revision: i64,
) -> DbResult<(Vec<Value>, Vec<String>, usize)> {
    let (rev, selected, total): (i64, Option<String>, usize) = c.query_row(
        "SELECT revision,selected_entry,total_count FROM queues WHERE id=? AND state='ready'",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if rev != revision {
        return Err(DbError::StaleRevision {
            expected: revision,
            actual: rev,
        });
    }
    let mut st=c.prepare("SELECT e.entry_id,e.track_id,e.original_position,s.payload_json FROM queue_entries e LEFT JOIN queue_snapshots s ON s.queue_id=e.queue_id AND s.entry_id=e.entry_id WHERE e.queue_id=? ORDER BY e.position")?;
    let mut rows = st.query([id])?;
    let mut items = vec![];
    let mut orig = vec![];
    let mut index = 0;
    while let Some(r) = rows.next()? {
        let entry: String = r.get(0)?;
        let track: String = r.get(1)?;
        let raw: Option<String> = r.get(3)?;
        let mut data = match raw {
            Some(raw) => val(&raw)?,
            None => hydrate(c, &track)?,
        };
        data["id"] = track.into();
        data["queueEntryId"] = entry.clone().into();
        if selected.as_ref() == Some(&entry) {
            index = items.len();
        }
        orig.push((r.get::<_, i64>(2)?, entry));
        items.push(data);
    }
    if items.len() != total {
        return Err(DbError::invalid_arg("队列不完整，未截断导出"));
    }
    orig.sort_by_key(|e| e.0);
    Ok((items, orig.into_iter().map(|e| e.1).collect(), index))
}
pub(super) fn hydrate(c: &Connection, id: &str) -> DbResult<Value> {
    let t = crate::library::get_track_by_id_conn(c, id)?
        .ok_or_else(|| DbError::invalid_arg(format!("缺少曲目快照：{id}")))?;
    let mut v = crate::music_search::track_data(c, &t)?;
    v.as_object_mut()
        .unwrap()
        .retain(|k, _| !k.starts_with("__legacy"));
    for (k, a) in [
        ("addedAt", json!(t.added_at)),
        ("lastPlayedAt", json!(t.last_played_at)),
        ("isLossless", json!(t.is_lossless)),
        ("isHiRes", json!(t.is_hi_res)),
        ("albumArtist", json!(t.album_artist)),
        ("genre", json!(t.genre)),
        ("composer", json!(t.composer)),
        ("releaseDate", json!(t.release_date)),
        ("trackNumber", json!(t.track_number)),
        ("discNumber", json!(t.disc_number)),
        ("channels", json!(t.channels)),
        ("year", json!(t.year)),
        ("sacdIsoTrack", json!(t.sacd_iso_track)),
        ("lyricsPath", json!(t.lyrics_path)),
        ("coverSource", json!(t.cover_source)),
    ] {
        if !a.is_null() {
            v[k] = a
        }
    }
    Ok(v)
}
pub(super) fn queue(c: &Connection) -> DbResult<Value> {
    let mut doc = serde_json::to_value(crate::queue_workspace::read_conn(c)?.data)?;
    for s in doc["sessions"].as_array_mut().unwrap() {
        let Some(q) = s.as_object_mut().unwrap().remove("libraryQueue") else {
            continue;
        };
        let (items, orig, index) = queue_entries(
            c,
            field(&q, "id")?,
            q["revision"]
                .as_i64()
                .ok_or_else(|| DbError::invalid_arg("队列修订号无效"))?,
        )?;
        s["currentEntryId"] = items
            .get(index)
            .map(|v| v["queueEntryId"].clone())
            .unwrap_or(Value::Null);
        s["entries"] = items.into();
        s["originalEntryIds"] = json!(orig);
    }
    Ok(doc)
}
pub(super) fn save_queue(tx: &Transaction<'_>, v: &Value, now: i64) -> DbResult<()> {
    let mut s = crate::queue_workspace::read_conn(tx)?;
    s.revision += 1;
    s.saved_at = stamp(tx, now)?;
    s.data = serde_json::from_value(v.clone())?;
    crate::queue_workspace::write_tx(tx, &s, now)
}
// No Electron track key can lack the colon between source and ID. Encode the
// bookmark UUID bytes so even a nonstandard ID cannot introduce that delimiter.
fn unresolved_bookmark_key(id:&str)->String {format!("gpui-unresolved/{}",id.as_bytes().iter().map(|b|format!("{b:02x}")).collect::<String>())}
pub(super) fn bookmarks(c: &Connection) -> DbResult<Value> {
    let mut rows = list_rows(
        c,
        "SELECT id,track_id AS trackKey,title AS label,position_sec AS positionSeconds,note,created_at AS createdAt,updated_at AS updatedAt FROM bookmarks ORDER BY created_at,id",
    )?;
    for r in &mut rows {
        let note = r.as_object_mut().unwrap().remove("note").unwrap();
        let raw = note.as_str().unwrap_or("");
        let extra: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        r["kind"] = if raw == "resume" || extra["kind"] == "resume" {
            "resume"
        } else {
            "manual"
        }
        .into();
        if let Some(old)=extra["unresolvedSourceKey"].as_str() {
            // Old Electron ignores this reserved key instead of attaching an
            // ambiguous native snapshot to a whole file. The raw key round-trips.
            r["unresolvedSourceKey"]=old.into();
            r["trackKey"]=unresolved_bookmark_key(r["id"].as_str().unwrap_or("")).into();
        }
        for key in ["trackId", "title", "artist"] {
            if !extra[key].is_null() {
                r[key] = extra[key].clone();
            }
        }
        for k in ["createdAt", "updatedAt"] {
            let original = r[k].as_i64().unwrap();
            r[k] = if extra[k].as_str().is_some() && ms(c, &extra[k]).ok() == Some(original) {
                extra[k].clone()
            } else {
                stamp(c, original)?.into()
            };
        }
    }
    let long = c
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain='backup:bookmark-threshold'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1200);
    Ok(json!({"schemaVersion":1,"longTrackResumeSeconds":long,"bookmarks":rows}))
}
pub(super) fn save_bookmarks(tx: &Transaction<'_>, v: &Value, now: i64) -> DbResult<()> {
    tx.execute("DELETE FROM bookmarks", [])?;
    for b in v["bookmarks"].as_array().unwrap() {
        let mut note = Map::new();
        note.insert("bookmarkKeyVersion".into(),2.into());
        for k in [
            "kind",
            "trackId",
            "title",
            "artist",
            "createdAt",
            "updatedAt",
        ] {
            if let Some(x) = b.get(k) {
                note.insert(k.into(), x.clone());
            }
        }
        let id=field(b,"id")?;
        let mut key=field(b,"trackKey")?;
        if key==unresolved_bookmark_key(id) && let Some(raw)=b["unresolvedSourceKey"].as_str() {
            key=raw; note.insert("unresolvedSourceKey".into(),raw.into());
        }
        tx.execute("INSERT INTO bookmarks(id,track_id,title,position_sec,note,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,key,field(b,"label")?,b["positionSeconds"].as_f64(),Value::Object(note).to_string(),ms(tx,&b["createdAt"])?,ms(tx,&b["updatedAt"])?])?;
    }
    kv(
        tx,
        "backup:bookmark-threshold",
        &v["longTrackResumeSeconds"],
        now,
    )
}
pub(super) fn kv(tx: &Transaction<'_>, k: &str, v: &Value, now: i64) -> DbResult<()> {
    tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO UPDATE SET revision=app_kv_domains.revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at",params![k,v.to_string(),now])?;
    Ok(())
}
pub(super) fn versions(c: &Connection) -> DbResult<Value> {
    let raw = c
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain='core:versions'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_else(|| "{}".into());
    let g = crate::version_rules::Graph::from_rows(&raw)?;
    Ok(json!({"version":1,"tracks":g.tracks,"albums":g.albums}))
}
pub(super) fn save_versions(tx: &Transaction<'_>, v: &Value, now: i64) -> DbResult<()> {
    let raw = tx
        .query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain='core:versions'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_else(|| "{}".into());
    let before = crate::version_rules::Graph::from_rows(&raw)?;
    let current: Value = val(&raw)?;
    let mut rows = current
        .as_object()
        .cloned()
        .ok_or_else(|| DbError::invalid_arg("本机版本数据无效"))?;
    for domain in ["tracks", "albums"] {
        for typ in ["versions", "families"] {
            let prefix = format!("{domain}:{typ}:");
            rows.retain(|k, _| !k.starts_with(&prefix));
            for item in v[domain][typ]
                .as_array()
                .ok_or_else(|| DbError::invalid_arg("版本关系无效"))?
            {
                rows.insert(format!("{prefix}{}", field(item, "id")?), item.clone());
            }
        }
    }
    let rows = Value::Object(rows);
    let after = crate::version_rules::Graph::from_rows(&rows.to_string())?;
    crate::version_store::project(tx, &before, &after)?;
    kv(tx, "core:versions", &rows, now)?;
    crate::library::bump_browse_revision_tx(tx, "catalog", now)?;
    Ok(())
}
pub(super) fn playlists(c: &Connection) -> DbResult<Value> {
    let heads = list_rows(
        c,
        "SELECT id,name,kind,description,cover_ref AS cover,is_favorites_backing AS isDefault,aggregate_rule_json AS rule,external_source_path AS externalSourcePath,metadata_json AS metadata,created_at AS createdAt,updated_at AS updatedAt FROM playlists ORDER BY created_at,id",
    )?;
    let mut arr = vec![];
    for head in heads {
        let id = field(&head, "id")?;
        let mut p = val(head["metadata"].as_str().unwrap_or("{}"))?;
        if !p.is_object() {
            p = json!({});
        }
        for k in [
            "id",
            "name",
            "kind",
            "description",
            "cover",
            "externalSourcePath",
        ] {
            if !head[k].is_null() {
                p[k] = head[k].clone();
            }
        }
        p["isDefault"] = (head["isDefault"] == 1).into();
        for k in ["createdAt", "updatedAt"] {
            p[k] = stamp(c, head[k].as_i64().unwrap())?.into();
        }
        if let Some(raw) = head["rule"].as_str() {
            p["aggregateRule"] = val(raw)?;
        }
        let mut items = vec![];
        let mut snaps = Map::new();
        let mut ext = vec![];
        let mut st=c.prepare("SELECT track_id,snapshot_json,external_entry_json FROM playlist_items WHERE playlist_id=? ORDER BY position,entry_id")?;
        let mut rows = st.query([id])?;
        while let Some(r) = rows.next()? {
            let track: String = r.get(0)?;
            let raw: Option<String> = r.get(1)?;
            let x: Option<String> = r.get(2)?;
            if let Some(raw) = raw {
                let v = val(&raw)?;
                if let Some(prior) = snaps.insert(track.clone(), v.clone())
                    && crate::playlist_migration::source_key(&v)?
                        != crate::playlist_migration::source_key(&prior)?
                {
                    return Err(DbError::invalid_arg(format!(
                        "歌单 {} 含两种同 ID 的来源，原版格式不能无损保存",
                        id
                    )));
                }
            }
            if let Some(x) = x {
                ext.push(val(&x)?);
            }
            items.push(track);
        }
        p["trackIds"] = json!(items);
        if !snaps.is_empty() {
            p["trackSnapshots"] = snaps.into();
        }
        if head["kind"] == "imported" {
            if !p["imported"].is_object() {
                return Err(DbError::invalid_arg("外部歌单缺少导入资料"));
            }
            p["imported"]["entries"] = ext.into();
        }
        arr.push(p);
    }
    Ok(arr.into())
}
pub(super) fn save_playlists(
    tx: &Transaction<'_>,
    v: &Value,
    version: u8,
    now: i64,
) -> DbResult<()> {
    let mut ids = BTreeSet::new();
    for p in v
        .as_array()
        .ok_or_else(|| DbError::invalid_arg("歌单不是数组"))?
    {
        let id = field(p, "id")?;
        if id.is_empty() || !ids.insert(id) {
            return Err(DbError::invalid_arg("歌单身份为空或重复"));
        }
        let existing = tx
            .query_row(
                "SELECT is_favorites_backing FROM playlists WHERE id=?",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .optional()?;
        if version == 2 && (p["isDefault"] == true || existing == Some(true)) {
            continue;
        }
        crate::playlist_migration::write_document(tx, p, None, now)?;
    }
    crate::library::bump_browse_revision_tx(tx, "playlists", now)?;
    Ok(())
}
pub(super) fn library(c: &Connection) -> DbResult<Value> {
    let mut st = c.prepare("SELECT id FROM tracks ORDER BY rowid_seq")?;
    let ids = st.query_map([], |r| r.get::<_, String>(0))?;
    let mut tracks = vec![];
    for id in ids {
        tracks.push(hydrate(c, &id?)?);
    }
    let mut roots =
        c.prepare("SELECT path FROM library_roots WHERE enabled=1 ORDER BY created_at,id")?;
    let folders = roots
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut ex = list_rows(
        c,
        "SELECT path AS filePath,reason,created_at AS excludedAt FROM library_exclusions ORDER BY path",
    )?;
    for row in &mut ex {
        let raw = row
            .as_object_mut()
            .unwrap()
            .remove("reason")
            .unwrap_or(Value::Null);
        let note: Value = serde_json::from_str(raw.as_str().unwrap_or("")).unwrap_or(Value::Null);
        row["title"] = note["title"].as_str().unwrap_or("").into();
        row["artist"] = note["artist"].as_str().unwrap_or("").into();
        row["excludedAt"] = stamp(c, row["excludedAt"].as_i64().unwrap())?.into();
    }
    Ok(
        json!({"version":2,"revision":crate::library::get_browse_revision_conn(c,"library")?,"tracks":tracks,"folders":folders,"exclusions":ex}),
    )
}
pub(super) fn save_library(
    tx: &Transaction<'_>,
    v: &Value,
    authorized: &[String],
    now: i64,
) -> DbResult<()> {
    use crate::library::{TrackInput, upsert_tracks_tx};
    let mut batch = vec![];
    let mut ids = BTreeSet::new();
    for t in v["tracks"].as_array().unwrap() {
        let id = field(t, "id")?;
        if id.is_empty() || !ids.insert(id.to_owned()) {
            return Err(DbError::invalid_arg("曲库歌曲身份重复或为空"));
        }
        // Preserve native media measurements and private file identities on unchanged records.
        let existing = crate::library::get_track_by_id_conn(tx, id)?;
        if existing.is_some() && hydrate(tx, id)? == *t {
            continue;
        }
        let file = field(t, "filePath")?;
        let string = |k: &str| t[k].as_str().unwrap_or("").to_owned();
        let audio = crate::legacy_sync::audio_projection(t, true);
        let native = existing.as_ref();
        let same_file = native.filter(|r| {
            crate::identity::normalize_portable_library_path(&r.portable_path)
                == crate::identity::normalize_portable_library_path(file)
        });
        let tr = TrackInput {
            id: id.into(),
            file_path: file.into(),
            source: t["source"].as_str().unwrap_or("local").into(),
            file_key: same_file.map(|r| r.file_key.clone()).unwrap_or_default(),
            source_track_id: t["ncmSongId"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| t["ncmSongId"].as_i64().map(|n| n.to_string())),
            album_id: t["albumId"].as_str().map(str::to_owned),
            release_date: t["releaseDate"].as_str().map(str::to_owned),
            cue_sheet_key: same_file.and_then(|r| r.cue_sheet_key.clone()),
            cue_track_no: t["cueTrackNo"]
                .as_i64()
                .or_else(|| t.get("cueRange").and_then(|_| t["trackNumber"].as_i64())),
            cue_start_sec: audio.cue_start,
            cue_end_sec: audio.cue_end,
            sacd_iso_track: t["sacdIsoTrack"].as_i64(),
            is_hi_res: audio.hi_res,
            cover_source: t["coverSource"].as_str().map(str::to_owned),
            added_at: t["addedAt"]
                .as_i64()
                .or_else(|| native.map(|r| r.added_at))
                .unwrap_or(now),
            play_count: t["playCount"].as_i64().unwrap_or(0),
            last_played_at: t["lastPlayedAt"]
                .as_i64()
                .or(t["lastPlayed"].as_i64())
                .unwrap_or(0),
            is_favorite: native.is_some_and(|r| r.is_favorite),
            rating_steps: native.and_then(|r| r.rating_steps),
            replaygain_json: t.get("replayGain").map(Value::to_string),
            cue_meta_json: t.get("cueRange").or(t.get("cueMeta")).map(Value::to_string),
            external_urls_json: t.get("externalUrls").map(Value::to_string),
            extra_tags_json: t.get("extraTags").map(Value::to_string),
            title: string("title"),
            artist: string("artist"),
            album: string("album"),
            album_artist: string("albumArtist"),
            genre: string("genre"),
            composer: string("composer"),
            duration: t["duration"].as_f64().unwrap_or(0.),
            year: t["year"].as_i64(),
            sample_rate: t["sampleRate"].as_i64(),
            bits_per_sample: audio.bit_depth,
            channels: t["channels"].as_i64(),
            bitrate: t["bitrate"].as_i64(),
            codec: audio.codec,
            is_lossless: audio.lossless,
            track_number: t["trackNumber"].as_i64(),
            disc_number: t["discNumber"].as_i64(),
            cover_ref: t["cover"].as_str().map(str::to_owned),
            lyrics_path: t["lyricsPath"].as_str().map(str::to_owned),
            source_payload_json: Some(t.to_string()),
            ..Default::default()
        };
        batch.push(tr);
    }
    if !batch.is_empty() {
        upsert_tracks_tx(tx, &batch, now, true)?;
        crate::local_catalog::index_committed(tx, batch.iter().map(|t| &t.id), now)?;
    }
    // Importing an index never grants access to an external folder. Only the interactive
    // folder picker or an existing user library root may authorize future scanning.
    for path in authorized {
        tx.execute("INSERT INTO library_roots(id,path,label,enabled,scan_mode,created_at,updated_at) VALUES(?1,?2,'',1,'recursive',?3,?3) ON CONFLICT(path) DO NOTHING",params![uuid::Uuid::new_v4().to_string(),path,now])?;
    }
    for ex in v["exclusions"].as_array().unwrap() {
        let file = field(ex, "filePath")?;
        let when = ex["excludedAt"]
            .as_str()
            .map(|_| ms(tx, &ex["excludedAt"]))
            .transpose()?
            .unwrap_or(now);
        tx.execute("INSERT INTO library_exclusions(path,reason,created_at) VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET reason=excluded.reason,created_at=excluded.created_at",params![file,json!({"title":ex["title"],"artist":ex["artist"]}).to_string(),when])?;
    }
    Ok(())
}
pub(super) fn stats(c: &Connection) -> DbResult<Value> {
    let mut tracks = Map::new();
    for mut t in list_rows(
        c,
        "SELECT stat_key AS key,title,artist,cover,seconds,plays,last_played_at AS lastPlayed,skips,completions,source_ids_json AS ids,track_snapshot_json AS snap FROM listening_track_stats",
    )? {
        let o = t.as_object_mut().unwrap();
        let key = o.remove("key").unwrap().as_str().unwrap().to_owned();
        if let Some(r) = o.remove("ids").and_then(|v| v.as_str().map(str::to_owned)) {
            o.insert("sourceIds".into(), val(&r)?);
        }
        if let Some(r) = o.remove("snap").and_then(|v| v.as_str().map(str::to_owned)) {
            o.insert("track".into(), val(&r)?);
        }
        tracks.insert(key, t);
    }
    let mut days = Map::new();
    for mut row in list_rows(
        c,
        "SELECT day_key AS day,stat_key AS key,seconds,plays,skips,completions,updated_at AS lastPlayed FROM listening_daily_stats",
    )? {
        let o = row.as_object_mut().unwrap();
        let day = o.remove("day").unwrap().as_str().unwrap().to_owned();
        let k = o.remove("key").unwrap().as_str().unwrap().to_owned();
        let sum = days.get(&day).and_then(Value::as_f64).unwrap_or(0.)
            + row["seconds"].as_f64().unwrap_or(0.);
        days.insert(day.clone(), json!(sum));
        if let Some(t) = tracks.get_mut(&k) {
            t["daily"][&day] = row;
        }
    }
    Ok(json!({"days":days,"tracks":tracks}))
}
pub(super) fn save_stats(tx: &Transaction<'_>, v: &Value, now: i64) -> DbResult<()> {
    for (k, t) in v["tracks"].as_object().unwrap() {
        tx.execute("INSERT INTO listening_track_stats(stat_key,title,artist,cover,seconds,plays,skips,completions,last_played_at,source_ids_json,track_snapshot_json,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(stat_key) DO UPDATE SET title=excluded.title,artist=excluded.artist,cover=excluded.cover,seconds=excluded.seconds,plays=excluded.plays,skips=excluded.skips,completions=excluded.completions,last_played_at=excluded.last_played_at,source_ids_json=excluded.source_ids_json,track_snapshot_json=excluded.track_snapshot_json,updated_at=excluded.updated_at",params![k,field(t,"title")?,field(t,"artist")?,t["cover"].as_str(),t["seconds"].as_f64(),t["plays"].as_i64().unwrap_or(0),t["skips"].as_i64().unwrap_or(0),t["completions"].as_i64().unwrap_or(0),t["lastPlayed"].as_i64().unwrap_or(0),t.get("sourceIds").unwrap_or(&json!([])).to_string(),t.get("track").map(Value::to_string),now])?;
        tx.execute("DELETE FROM listening_daily_stats WHERE stat_key=?", [k])?;
        if let Some(ds) = t["daily"].as_object() {
            for (d, st) in ds {
                tx.execute("INSERT INTO listening_daily_stats(day_key,stat_key,seconds,plays,skips,completions,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![d,k,st["seconds"].as_f64().unwrap_or(0.),st["plays"].as_i64().unwrap_or(0),st["skips"].as_i64().unwrap_or(0),st["completions"].as_i64().unwrap_or(0),st["lastPlayed"].as_i64().unwrap_or(0)])?;
            }
        }
    }
    // Old backups can contain day totals without per-track daily rows. Keep only
    // the unattributed difference, so restoring twice never adds the same listening time.
    for (d, value) in v["days"].as_object().unwrap() {
        tx.execute(
            "DELETE FROM listening_daily_stats WHERE day_key=? AND stat_key=''",
            [d],
        )?;
        let n: f64 = tx.query_row(
            "SELECT coalesce(sum(seconds),0) FROM listening_daily_stats WHERE day_key=?",
            [d],
            |r| r.get(0),
        )?;
        let remainder = value.as_f64().unwrap_or(0.) - n;
        if remainder > 0. {
            tx.execute("INSERT INTO listening_daily_stats(day_key,stat_key,seconds,plays,skips,completions,updated_at) VALUES(?1,'',?2,0,0,0,?3)",params![d,remainder,now])?;
        }
    }
    Ok(())
}
