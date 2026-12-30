//! Plugin import contract matching shared/pluginPlaylistImport.ts and CorePlaylistService.
//! Resolves the complete library through indexed paths and persists one atomic batch.
use crate::{DbError, DbResult, TwilightDb, library, playlist_lifecycle::normalize_playlist_name};
use rusqlite::{Connection, OptionalExtension, functions::FunctionFlags, params};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct RequestEntry {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub playlist_id: String,
    /// Source host reports matched occurrences, including ones already present in the target.
    pub imported_count: usize,
    pub unresolved_entries: usize,
    pub warnings: Vec<String>,
}

pub fn normalize_request(value: &Value) -> DbResult<Vec<RequestEntry>> {
    let object = value.as_object().ok_or_else(|| DbError::invalid_arg("导入请求必须是对象"))?;
    let rows = object.get("playlists").and_then(Value::as_array)
        .ok_or_else(|| DbError::invalid_arg("playlists 必须是数组"))?;
    if rows.is_empty() { return Err(DbError::invalid_arg("playlists 不能为空")); }
    if rows.len() > 1_000 { return Err(DbError::invalid_arg("一次最多导入 1000 个歌单")); }
    let mut total = 0usize;
    let mut result = Vec::new();
    for row in rows {
        let Some(row) = row.as_object() else { continue };
        let paths = row.get("paths").and_then(Value::as_array)
            .ok_or_else(|| DbError::invalid_arg("paths 必须是数组"))?;
        let paths: Vec<String> = paths.iter().filter_map(Value::as_str).map(str::trim)
            .filter(|path| !path.is_empty() && !path.contains('\0')).map(str::to_owned).collect();
        if paths.is_empty() { continue; }
        if paths.len() > 20_000 { return Err(DbError::invalid_arg("单个歌单超过 20,000 条上限")); }
        total += paths.len();
        if total > 200_000 { return Err(DbError::invalid_arg("一次最多导入 200,000 条曲目")); }
        let name = normalize_playlist_name(row.get("name").and_then(Value::as_str).unwrap_or(""))?;
        result.push(RequestEntry { name, paths });
    }
    if result.is_empty() { return Err(DbError::invalid_arg("playlists 里没有可导入的曲目")); }
    Ok(result)
}

/// This is the original playlist matching key, not the native physical-file identity.
/// Windows drive paths are fully lowercased; relative, POSIX and UNC paths preserve case.
fn matching_path(raw: &str) -> String {
    let mut value = String::new();
    for ch in raw.chars() {
        let ch = if ch == '/' { '\\' } else { ch };
        if ch != '\\' || !value.ends_with('\\') { value.push(ch); }
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        value.to_lowercase()
    } else { value }
}

pub(crate) fn register(connection: &Connection) -> DbResult<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS;
    connection.create_scalar_function("te_playlist_import_path", 1, flags, |ctx| {
        Ok(matching_path(&ctx.get::<String>(0)?))
    })?;
    connection.create_scalar_function("te_playlist_import_reverse", 1, flags, |ctx| {
        Ok(matching_path(&ctx.get::<String>(0)?).chars().rev().collect::<String>())
    })?;
    Ok(())
}

/// Install with the database migration after register() is part of every connection setup.
/// Existing writes then maintain these exact/suffix indexes automatically.
pub(crate) const INDEX_SQL: &str = "
CREATE INDEX IF NOT EXISTS tracks_plugin_import_path ON tracks(te_playlist_import_path(portable_path));
CREATE INDEX IF NOT EXISTS tracks_plugin_import_reverse ON tracks(te_playlist_import_reverse(portable_path));
";

fn match_path(connection: &Connection, raw: &str) -> DbResult<Option<String>> {
    let key = matching_path(raw);
    let exact = connection.query_row(
        "SELECT id FROM tracks WHERE te_playlist_import_path(portable_path)=?1 ORDER BY rowid_seq DESC LIMIT 1",
        [&key], |row| row.get(0),
    ).optional()?;
    let bytes = key.as_bytes();
    let drive_absolute = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if exact.is_some() || key.is_empty() || key.starts_with('\\') || drive_absolute { return Ok(exact); }
    let prefix: String = format!("\\{key}").chars().rev().collect();
    let upper = format!("{}]", prefix.strip_suffix('\\').unwrap_or(&prefix));
    let mut statement = connection.prepare_cached(
        "SELECT id FROM tracks WHERE te_playlist_import_reverse(portable_path)>=?1 AND te_playlist_import_reverse(portable_path)<?2 LIMIT 2"
    )?;
    let candidates = statement.query_map(params![prefix, upper], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(if candidates.len() == 1 { candidates.into_iter().next() } else { None })
}

/// Source `toPlaylistTrackSnapshot` retains route/display fields but excludes lyrics,
/// analysis and matching payloads. Hydrate extension data before selecting that shape;
/// a TrackRecord alone cannot represent CUE encodings or SACD stream selectors.
fn playlist_snapshot(connection: &Connection, track: &library::TrackRecord) -> DbResult<Value> {
    let mut hydrated = crate::music_search::track_data(connection, track)?;
    hydrated["albumArtist"] = track.album_artist.clone().into();
    hydrated["dir"] = track.dir_path.clone().into();
    hydrated["addedAt"] = track.added_at.into();
    for (key, value) in [
        ("releaseDate", track.release_date.clone().map(Value::String)),
        ("discNumber", track.disc_number.map(Value::from)),
        ("trackNumber", track.track_number.map(Value::from)),
    ] {
        if let Some(value) = value { hydrated[key] = value; }
    }
    if hydrated.get("size").is_none() {
        let size: Option<i64> = connection.query_row("SELECT size FROM physical_files WHERE file_key=?1", [&track.file_key], |row| row.get(0)).optional()?;
        hydrated["size"] = size.unwrap_or(0).into();
    }
    let mut snapshot = serde_json::Map::new();
    for key in [
        "id", "isrc", "title", "artist", "artists", "album", "releaseDate", "genre",
        "albumArtist", "albumId", "discNumber", "trackNumber", "filePath", "fileName", "dir",
        "subTrack", "cueRange", "cueSheetPath", "cueEncoding", "duration", "size", "cover",
        "coverSmall", "coverSmallSource", "coverSource", "source", "ncmSongId", "networkSource",
        "audioFingerprint", "streamQuality", "format", "sampleRate", "bitrate", "bitDepth", "bpm",
        "addedAt", "replayGainTrackGainDb", "replayGainAlbumGainDb", "replayGainTrackPeak",
        "replayGainAlbumPeak", "r128TrackGainDb", "r128AlbumGainDb",
        // Native legacy imports retain the observed ISO route alongside the source subTrack.
        "sacdSource",
    ] {
        if let Some(value) = hydrated.get(key) { snapshot.insert(key.into(), value.clone()); }
    }
    if track.source == "local" && let Some(value) = hydrated.get("streamUrl") {
        snapshot.insert("streamUrl".into(), value.clone());
    }
    snapshot.insert("lyrics".into(), Value::Null);
    Ok(snapshot.into())
}

pub fn import(db: &TwilightDb, request: &Value) -> DbResult<Vec<ImportResult>> {
    // All shape/name/size validation completes before a playlist can be mutated.
    let batch = normalize_request(request)?;
    db.write(|transaction| {
        let mut results = Vec::with_capacity(batch.len());
        let mut resolved = HashMap::<String, Option<String>>::new();
        for entry in &batch {
            let mut ids = Vec::with_capacity(entry.paths.len());
            let mut missing = 0;
            for path in &entry.paths {
                let matched = match resolved.get(path) {
                    Some(id) => id.clone(),
                    None => { let id = match_path(transaction, path)?; resolved.insert(path.clone(), id.clone()); id }
                };
                if let Some(id) = matched { ids.push(id); } else { missing += 1; }
            }
            let imported_count = ids.len();
            let existing: Option<(String, String)> = transaction.query_row(
                "SELECT id,kind FROM playlists WHERE name=?1 AND kind!='aggregate' ORDER BY created_at LIMIT 1",
                [&entry.name], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            if let Some((id, kind)) = &existing
                && kind == "imported"
            {
                let snapshots = ids.iter().map(|id| {
                    let track = library::get_track_by_id_conn(transaction, id)?
                        .ok_or_else(|| DbError::NotFound("匹配的曲目已变化".into()))?;
                    playlist_snapshot(transaction, &track)
                }).collect::<DbResult<Vec<_>>>()?;
                crate::queue_external_playlist::append_many_tx(transaction, id, &snapshots, library::now_epoch_ms())?;
                results.push(ImportResult { playlist_id:id.clone(),imported_count,unresolved_entries:missing,warnings:Vec::new() });
                continue;
            }
            let mut repaired_snapshots = false;
            let mut snapshot_ids = HashSet::new();
            if let Some((id, kind)) = &existing
                && kind == "manual"
            {
                let mut known = transaction.prepare_cached("SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND track_id=?2 AND snapshot_json IS NOT NULL)")?;
                let unchanged = ids.iter().map(|track_id| known.query_row(params![id,track_id],|row|row.get::<_,bool>(0)))
                    .collect::<rusqlite::Result<Vec<_>>>()?.into_iter().all(|present|present);
                if unchanged {
                    results.push(ImportResult { playlist_id:id.clone(),imported_count,unresolved_entries:missing,warnings:Vec::new() });
                    continue;
                }
                // Source imports hydrate snapshots that a legacy member may lack, without
                // replacing its occurrence or an existing snapshot with newer metadata.
                for track_id in &ids {
                    let missing_snapshot: bool = transaction.query_row(
                        "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND track_id=?2 AND snapshot_json IS NULL)",
                        params![id,track_id], |row| row.get(0),
                    )?;
                    if missing_snapshot {
                        snapshot_ids.insert(track_id.clone());
                        repaired_snapshots = true;
                    }
                }
            }
            for track_id in &ids {
                let absent = if let Some((id, _)) = &existing {
                    !transaction.query_row("SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND track_id=?2)", params![id,track_id], |row| row.get::<_,bool>(0))?
                } else { true };
                if absent { snapshot_ids.insert(track_id.clone()); }
            }
            let records = ids.iter().map(|id| library::get_track_by_id_conn(transaction, id)?
                .ok_or_else(|| DbError::NotFound("匹配的曲目已变化".into())));
            // Uses the established same-name lookup, occurrence ID and deduplication writer.
            // Any later target/write failure rolls back every earlier item in this batch.
            let (playlist_id, added) = crate::personal::append_manual_tx(transaction, None, &entry.name, records, None)?;
            for track_id in snapshot_ids {
                let track = library::get_track_by_id_conn(transaction, &track_id)?
                    .ok_or_else(|| DbError::NotFound("匹配的曲目已变化".into()))?;
                let snapshot = playlist_snapshot(transaction, &track)?;
                transaction.execute("UPDATE playlist_items SET snapshot_json=?3 WHERE playlist_id=?1 AND track_id=?2", params![playlist_id,track_id,snapshot.to_string()])?;
            }
            if repaired_snapshots && added == 0 {
                transaction.execute("UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1", params![playlist_id,library::now_epoch_ms()])?;
            }
            results.push(ImportResult { playlist_id, imported_count, unresolved_entries: missing, warnings: Vec::new() });
        }
        Ok(results)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn original_validation_rejects_bad_last_item_and_exact_limits() {
        let first = json!({"name":" One  list ","paths":[" a.flac ",null,"", "\u{0}"]});
        let value = json!({"playlists":[first.clone(),{"name":"x".repeat(81),"paths":["b.flac"]}]});
        assert!(normalize_request(&value).is_err());
        let accepted = normalize_request(&json!({"playlists":[first]})).unwrap();
        assert_eq!(accepted[0].name, "One list");
        assert_eq!(accepted[0].paths, ["a.flac"]);
        assert!(normalize_request(&json!({"playlists":[{"name":"😀".repeat(41),"paths":["x"]}]})).is_err());
        assert!(normalize_request(&json!({"playlists":[{"name":"Limit","paths":vec!["x";20_000]}]})).is_ok());
        assert!(normalize_request(&json!({"playlists":[{"name":"Limit","paths":vec!["x";20_001]}]})).is_err());
        let row = json!({"name":"Limit","paths":["x"]});
        assert!(normalize_request(&json!({"playlists":vec![row.clone();1_000]})).is_ok());
        assert!(normalize_request(&json!({"playlists":vec![row;1_001]})).is_err());
    }

    #[test]
    fn original_matching_normalizes_only_absolute_drive_case() {
        assert_eq!(matching_path("D:/Music/岸/A.FLAC"), "d:\\music\\岸\\a.flac");
        assert_eq!(matching_path("Music/A.FLAC"), "Music\\A.FLAC");
        assert_eq!(matching_path("//Server/Music/A.FLAC"), "\\Server\\Music\\A.FLAC");
    }

    #[test]
    fn v21_migration_populates_indexes_and_reopened_writers_maintain_them() {
        use crate::library::{TrackInput, upsert_tracks};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("library.sqlite");
        let record = |id: &str, path: &str| TrackInput {
            id: id.into(), title: id.into(), artist: "Bridge".into(), source: "local".into(),
            file_path: path.into(), ..Default::default()
        };
        {
            let db = TwilightDb::open(&path).unwrap();
            upsert_tracks(&db, &[
                record("older", "D:/Music/Same.flac"), record("newer", "D:/Music/Same.flac"),
                record("literal", "D:/Music/100%_hit.flac"),
                record("ambiguous1", "D:/First/Collision.flac"), record("ambiguous2", "D:/Second/Collision.flac"),
            ]).unwrap();
            db.write(|tx| {
                tx.execute_batch("DROP TABLE playlist_history; DROP INDEX tracks_plugin_import_path; DROP INDEX tracks_plugin_import_reverse; PRAGMA user_version=21;")?;
                Ok(())
            }).unwrap();
        }
        let db = TwilightDb::open(&path).unwrap();
        db.read(|conn| {
            assert_eq!(conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))?, crate::schema::SCHEMA_VERSION);
            assert_eq!(match_path(conn, "d:/MUSIC/SAME.flac")?.as_deref(), Some("newer"));
            assert_eq!(match_path(conn, "100%_hit.flac")?.as_deref(), Some("literal"));
            assert_eq!(match_path(conn, "collision.flac")?, None);
            let exact: String = conn.query_row("EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE te_playlist_import_path(portable_path)=?1", ["sample"], |row| row.get(3))?;
            assert!(exact.contains("tracks_plugin_import_path"), "{exact}");
            let suffix: String = conn.query_row("EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE te_playlist_import_reverse(portable_path)>=?1 AND te_playlist_import_reverse(portable_path)<?2 LIMIT 2", ["a", "b"], |row| row.get(3))?;
            assert!(suffix.contains("tracks_plugin_import_reverse"), "{suffix}");
            Ok(())
        }).unwrap();
        upsert_tracks(&db, &[record("literal", "D:/Moved/renamed.flac")]).unwrap();
        db.read(|conn| {
            assert_eq!(match_path(conn, "100%_hit.flac")?, None);
            assert_eq!(match_path(conn, "renamed.flac")?.as_deref(), Some("literal"));
            Ok(())
        }).unwrap();
        let id = import(&db, &json!({"playlists":[{"name":"Durable","paths":["renamed.flac"]}]})).unwrap()[0].playlist_id.clone();
        drop(db);
        let reopened = TwilightDb::open(&path).unwrap();
        assert_eq!(crate::personal::get_playlist_items(&reopened, &id).unwrap()[0].track_id, "literal");
    }

    #[test]
    fn repeated_import_keeps_revision_and_repairs_only_missing_snapshots() {
        use crate::library::{TrackInput, upsert_tracks};
        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(&db, &[TrackInput { id:"one".into(), title:"Original".into(), artist:"Bridge".into(), source:"local".into(), file_path:"D:/Music/A.flac".into(), ..Default::default() }]).unwrap();
        let request = json!({"playlists":[{"name":"Keep","paths":["D:/Music/A.flac","D:/Music/A.flac"]}]});
        let result = import(&db, &request).unwrap();
        assert_eq!(result[0].imported_count, 2);
        let id = &result[0].playlist_id;
        let state = || db.read(|conn| Ok((
            conn.query_row("SELECT revision FROM playlists WHERE id=?1", [id], |row| row.get::<_,i64>(0))?,
            library::get_browse_revision_conn(conn, "playlists")?,
            conn.query_row("SELECT entry_id,snapshot_json FROM playlist_items WHERE playlist_id=?1", [id], |row| Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?)))?,
        ))).unwrap();
        let before = state();
        import(&db, &request).unwrap();
        assert_eq!(state(), before);
        db.write(|tx| {tx.execute("UPDATE playlist_items SET snapshot_json=NULL WHERE playlist_id=?1", [id])?;Ok(())}).unwrap();
        import(&db, &request).unwrap();
        let repaired = state();
        assert_eq!(repaired.0, before.0 + 1);
        assert_eq!(repaired.2.0, before.2.0);
        assert!(repaired.2.1.is_some());
        import(&db, &request).unwrap();
        assert_eq!(state(), repaired);
    }

    #[test]
    fn imported_snapshots_keep_cue_and_iso_routes_without_heavy_payloads() {
        use crate::library::{TrackInput, upsert_tracks};
        let db = TwilightDb::open_in_memory().unwrap();
        let cue_payload = json!({
            "cueRange":{"startSeconds":1.0,"endSeconds":2.0,"pregapSeconds":0.5},
            "cueSheetPath":"D:/Music/disc.cue","cueEncoding":"gb18030",
            "artists":[{"name":"Artist","id":"performer"}],"audioFingerprint":{"version":1,"hash":"retained"},
            "replayGainTrackGainDb":-6.5,"size":456,"albumId":"album-1",
            "lyrics":"long lyrics","translatedLyrics":"translation","romanizedLyrics":"romanization",
            "bpmAnalysis":{"tempoMap":[1,2,3]},"metadataMatch":{"retainedInLibrary":true},"customHeavy":{"omit":true}
        });
        let mut cue = TrackInput {id:"cue".into(),title:"CUE part".into(),artist:"Artist".into(),source:"local".into(),
            file_path:"D:/Music/disc.flac".into(),cue_start_sec:Some(12.5),cue_end_sec:Some(45.0),track_number:Some(3),
            source_payload_json:Some(cue_payload.to_string()),..Default::default()};
        let iso = TrackInput {id:"iso".into(),title:"Multichannel".into(),source:"local".into(),file_path:"D:/Music/disc.iso".into(),sacd_iso_track:Some(2),
            source_payload_json:Some(json!({"subTrack":"mch:2","sacdSource":"D:/Music/disc.iso?area=mch&track=2"}).to_string()),..Default::default()};
        upsert_tracks(&db,&[cue.clone(),iso]).unwrap();
        let request=json!({"playlists":[{"name":"Routes","paths":["D:/Music/disc.flac","D:/Music/disc.iso"]}]});
        let id=import(&db,&request).unwrap()[0].playlist_id.clone();
        let rows=crate::personal::get_playlist_items(&db,&id).unwrap();
        let saved:Value=serde_json::from_str(rows[0].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(saved["cueRange"],json!({"startSeconds":12.5,"endSeconds":45.0,"pregapSeconds":0.5}));
        assert_eq!(saved["cueSheetPath"],"D:/Music/disc.cue");assert_eq!(saved["cueEncoding"],"gb18030");
        assert_eq!(saved["trackNumber"],3);assert_eq!(saved["albumId"],"album-1");assert_eq!(saved["size"],456);
        assert_eq!(saved["artists"],cue_payload["artists"]);assert_eq!(saved["audioFingerprint"],cue_payload["audioFingerprint"]);
        assert_eq!(saved["replayGainTrackGainDb"],-6.5);assert_eq!(saved["lyrics"],Value::Null);
        for key in ["translatedLyrics","romanizedLyrics","bpmAnalysis","metadataMatch","customHeavy"] {assert!(saved.get(key).is_none(),"{key}");}
        let saved_iso:Value=serde_json::from_str(rows[1].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(saved_iso["subTrack"],"D:/Music/disc.iso?area=mch&track=2");
        assert_eq!(saved_iso["sacdSource"],saved_iso["subTrack"]);

        cue.title="Updated library title".into();cue.cue_start_sec=Some(20.0);upsert_tracks(&db,&[cue]).unwrap();
        import(&db,&request).unwrap();
        let repeated=crate::personal::get_playlist_items(&db,&id).unwrap();
        assert_eq!(repeated[0].snapshot_json,rows[0].snapshot_json);
        assert_eq!(repeated[0].entry_id,rows[0].entry_id);
        db.write(|tx|{tx.execute("UPDATE playlist_items SET snapshot_json=NULL WHERE playlist_id=?1 AND track_id='cue'",[&id])?;Ok(())}).unwrap();
        import(&db,&request).unwrap();
        let repaired=crate::personal::get_playlist_items(&db,&id).unwrap();
        let repaired_value:Value=serde_json::from_str(repaired[0].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(repaired_value["title"],"Updated library title");assert_eq!(repaired_value["cueRange"]["startSeconds"],20.0);
        assert_eq!(repaired_value["cueEncoding"],"gb18030");assert_eq!(repaired[0].entry_id,rows[0].entry_id);

        db.write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,revision,created_at,updated_at,metadata_json) VALUES('external','External','imported',1,1,1,?1)",
            [json!({"imported":{"version":1,"generation":"original","membershipRevision":0,"source":{"kind":"file","path":"source.m3u8"}}}).to_string()])?;Ok(())}).unwrap();
        import(&db,&json!({"playlists":[{"name":"External","paths":["D:/Music/disc.iso","D:/Music/disc.iso"]}]})).unwrap();
        let external=crate::personal::get_playlist_items(&db,"external").unwrap();
        assert_eq!(external.len(),2);assert_ne!(external[0].entry_id,external[1].entry_id);
        for item in external {let value:Value=serde_json::from_str(item.snapshot_json.as_deref().unwrap()).unwrap();assert_eq!(value["subTrack"],saved_iso["subTrack"]);}
    }

    #[test]
    fn full_library_matching_is_durable_ordered_and_one_batch_is_atomic() {
        use crate::{library::{TrackInput, upsert_tracks}, personal::{get_playlist_items, list_playlists}};
        let db = TwilightDb::open_in_memory().unwrap();
        let records: Vec<_> = (0..50_055).map(|index| TrackInput {
            id:format!("source:{index}"),title:format!("Track {index}"),artist:"Bridge".into(),source:"local".into(),
            file_path:format!("D:/Music/{index}.flac"),duration:180.,..Default::default()
        }).collect();
        upsert_tracks(&db, &records).unwrap();
        let request = json!({"playlists":[
            {"name":"Late tracks","paths":["d:/MUSIC/50050.flac","music/50051.flac","missing.flac"]},
            {"name":"Late tracks","paths":["d:/Music/50052.flac","d:/Music/50050.flac"]}
        ]});
        let result = import(&db, &request).unwrap();
        assert_eq!(result[0].imported_count, 2);
        assert_eq!(result[0].unresolved_entries, 1);
        assert_eq!(result[0].playlist_id, result[1].playlist_id);
        let id = &result[0].playlist_id;
        let rows = get_playlist_items(&db, id).unwrap();
        assert_eq!(rows.iter().map(|row|row.track_id.as_str()).collect::<Vec<_>>(),["source:50050","source:50051","source:50052"]);
        let before_ids = rows.iter().map(|row|row.entry_id.clone()).collect::<Vec<_>>();
        import(&db,&request).unwrap();
        assert_eq!(get_playlist_items(&db,id).unwrap().iter().map(|row|row.entry_id.clone()).collect::<Vec<_>>(),before_ids);
        let before = list_playlists(&db).unwrap().len();
        assert!(import(&db,&json!({"playlists":[
            {"name":"Valid first","paths":["D:/Music/1.flac"]},
            {"name":"x".repeat(81),"paths":["D:/Music/2.flac"]}
        ]})).is_err());
        assert_eq!(list_playlists(&db).unwrap().len(),before);
        db.write(|tx| {tx.execute_batch("CREATE TRIGGER reject_plugin_import BEFORE INSERT ON playlist_items WHEN NEW.track_id='source:2' BEGIN SELECT RAISE(ABORT,'fixture write failure'); END")?;Ok(())}).unwrap();
        assert!(import(&db,&json!({"playlists":[
            {"name":"Valid first","paths":["D:/Music/1.flac"]},
            {"name":"Failed last","paths":["D:/Music/2.flac"]}
        ]})).is_err());
        assert_eq!(list_playlists(&db).unwrap().len(),before);
    }
}
