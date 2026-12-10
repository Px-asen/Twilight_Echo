//! Zero-loss, read-only incremental synchronization from legacy Electron userData
//! (`%APPDATA%\TwilightEcho`: `music-library.sqlite`, `core-state.sqlite`, and JSON stores).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::DbResult;
use crate::library::{
    CueSheetInput, PhysicalFileInput, TrackInput, now_epoch_ms, rebuild_all_collections_tx,
    upsert_cue_sheets_tx, upsert_physical_files_tx, upsert_tracks_tx,
};
use crate::personal::{PreferenceState, build_target_key};
use crate::pool::TwilightDb;

const LEGACY_AUDIO_PROJECTION_VERSION: i64 = 2;

/// Per-domain delta counters returned by [`sync_from_legacy_userdata`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacySyncReport {
    /// Whether any legacy userData root or files were discovered.
    pub found: bool,
    /// Path that was inspected.
    pub root_dir: Option<PathBuf>,
    /// Physical files upserted in this sync pass.
    pub files_synced: usize,
    /// CUE sheets upserted in this sync pass.
    pub cues_synced: usize,
    /// Tracks inserted or updated in this sync pass.
    pub tracks_synced: usize,
    /// Tracks removed because they were deleted in legacy userData.
    pub tracks_removed: usize,
    /// Playlists synced (from SQLite envelope or `playlists.json`).
    pub playlists_synced: usize,
    /// Source deletions applied only to unchanged imported records.
    #[serde(default)]
    pub playlists_removed: usize,
    /// Retained local changes requiring a migration conflict decision.
    #[serde(default)]
    pub playlist_conflicts: usize,
    /// Ratings synced.
    pub ratings_synced: usize,
    /// Preferences synced.
    pub preferences_synced: usize,
    /// Tags + tag assignments synced.
    pub tags_synced: usize,
    /// Focus presets synced.
    pub focus_presets_synced: usize,
    /// Genres synced.
    pub genres_synced: usize,
    /// Catalog entities / version sources synced.
    pub catalog_items_synced: usize,
    /// Listening track/day stat entries merged via monotonic `MAX`.
    pub listening_stats_synced: usize,
    /// Playback queues synced.
    pub queues_synced: usize,
    /// JSON domains (`settings.json`, etc.) synced into `app_kv_domains`.
    pub json_domains_synced: usize,
    /// Renderer collection preferences recovered from a private Chromium storage snapshot.
    #[serde(default)]
    pub browser_preferences: crate::legacy_local_storage::ImportReport,
}

#[derive(Debug, Clone, Default)]
struct WatermarkRecord {
    watermark_revision: i64,
    watermark_ms: i64,
    watermark_text: String,
    source_mtime_ms: i64,
    source_size: i64,
}

/// Resolves the default legacy Electron userData directory (`%APPDATA%\TwilightEcho` on Windows).
pub fn detect_legacy_userdata_dir() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let p = PathBuf::from(appdata).join("TwilightEcho");
        if p.exists() {
            return Some(p);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("TwilightEcho");
        if p.exists() {
            return Some(p);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(xdg).join("TwilightEcho");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Performs an incremental, read-only sync from legacy Electron userData (`legacy_root` or
/// auto-detected `%APPDATA%\TwilightEcho`).
///
/// SQLite opens private copies of the original database and its committed WAL, using
/// READ_ONLY and query_only; it never creates sidecars in the original directory. Repeat runs skip unchanged
/// domains via `legacy_sync_watermarks`.
pub fn sync_from_legacy_userdata(
    db: &TwilightDb,
    legacy_root: Option<&Path>,
) -> DbResult<LegacySyncReport> {
    if let Some(saved) = crate::legacy_offline::status(db)? {
        let completed = crate::legacy_offline::complete(db, &saved.source_root)?;
        return Ok(LegacySyncReport { found: true, root_dir: Some(completed.source_root), ..Default::default() });
    }
    let resolved = match legacy_root {
        Some(p) => Some(p.to_path_buf()),
        None => detect_legacy_userdata_dir(),
    };
    let Some(root) = resolved.filter(|p| p.exists()) else {
        return Ok(LegacySyncReport::default());
    };

    let mut report = LegacySyncReport {
        found: true,
        root_dir: Some(root.clone()),
        ..Default::default()
    };

    let core_db_path = root.join("core-state.sqlite");
    let core=crate::legacy_sqlite_snapshot::Snapshot::open(&core_db_path)?;
    let versions=match &core{Some(view)=>load_version_source(view.path(),&core_db_path)?,None=>None};
    let lib_db_path = root.join("music-library.sqlite");
    let library=crate::legacy_sqlite_snapshot::Snapshot::open(&lib_db_path)?;
    if let Some(view)=&library{
        sync_music_library_sqlite(db, &lib_db_path,view.path(), &mut report, versions.as_ref())?;
    } else if let Some(src) = &versions {
        report.json_domains_synced +=
            usize::from(db.write(|tx| crate::version_store::import_tx(tx, src, now_epoch_ms()))?);
    }

    if let Some(view)=&core{
        sync_core_state_sqlite(db, &core_db_path,view.path(), &mut report)?;
    }

    let playlists = crate::playlist_migration::migrate_with_snapshot(db, &root,library.as_ref().map(|s|s.path()))?;
    report.playlists_synced += playlists.applied;
    report.playlists_removed = playlists.removed;
    report.playlist_conflicts = playlists.conflicts;
    sync_legacy_json_files(db, &root, &mut report)?;
    report.browser_preferences = crate::legacy_local_storage::import(db, &root)?;
    report.json_domains_synced += report.browser_preferences.imported;
    if crate::queue_workspace::import_legacy_directory(db, &root)? {
        report.json_domains_synced += 1;
    }

    tracing::debug!(
        tracks_synced = report.tracks_synced,
        tracks_removed = report.tracks_removed,
        playlists_synced = report.playlists_synced,
        listening_stats_synced = report.listening_stats_synced,
        "legacy userData incremental sync finished"
    );

    Ok(report)
}

fn open_legacy_sqlite_readonly(path: &Path) -> DbResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA busy_timeout = 2000;")?;
    Ok(conn)
}

fn table_exists(conn: &Connection, table_name: &str) -> DbResult<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?1 LIMIT 1",
            params![table_name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn file_mtime_size(path: &Path) -> (i64, i64) {
    let Ok(meta) = fs::metadata(path) else {
        return (0, 0);
    };
    let size = meta.len() as i64;
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    (mtime_ms, size)
}

fn read_watermark(tx: &Transaction<'_>, domain: &str) -> DbResult<WatermarkRecord> {
    let row: Option<(i64, i64, String, i64, i64)> = tx
        .query_row(
            "SELECT watermark_revision, watermark_ms, watermark_text, source_mtime_ms, source_size
             FROM legacy_sync_watermarks WHERE domain = ?1",
            params![domain],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    Ok(row
        .map(|r| WatermarkRecord {
            watermark_revision: r.0,
            watermark_ms: r.1,
            watermark_text: r.2,
            source_mtime_ms: r.3,
            source_size: r.4,
        })
        .unwrap_or_default())
}

fn write_watermark(
    tx: &Transaction<'_>,
    domain: &str,
    rec: &WatermarkRecord,
    now_ms: i64,
) -> DbResult<()> {
    tx.execute(
        "INSERT INTO legacy_sync_watermarks(domain, watermark_revision, watermark_ms, watermark_text, source_mtime_ms, source_size, synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(domain) DO UPDATE SET
            watermark_revision = excluded.watermark_revision,
            watermark_ms = excluded.watermark_ms,
            watermark_text = excluded.watermark_text,
            source_mtime_ms = excluded.source_mtime_ms,
            source_size = excluded.source_size,
            synced_at = excluded.synced_at",
        params![
            domain,
            rec.watermark_revision,
            rec.watermark_ms,
            rec.watermark_text,
            rec.source_mtime_ms,
            rec.source_size,
            now_ms,
        ],
    )?;
    Ok(())
}

fn read_legacy_meta_i64(conn: &Connection, key: &str) -> DbResult<Option<i64>> {
    if !table_exists(conn, "meta")? {
        return Ok(None);
    }
    let val: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(val.and_then(|s| s.trim().parse::<i64>().ok()))
}

fn load_version_source(path: &Path, original_path:&Path) -> DbResult<Option<crate::version_store::Incoming>> {
    if !path.is_file() {
        return Ok(None);
    }
    let c = open_legacy_sqlite_readonly(path)?;
    let tx = c.unchecked_transaction()?;
    if !table_exists(&tx, "core_domain_revisions")? || !table_exists(&tx, "core_state")? {
        return Ok(None);
    }
    let Some(revision) = tx
        .query_row(
            "SELECT revision FROM core_domain_revisions WHERE domain='versions'",
            [],
            |r| r.get(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let rows = {
        let mut st = tx.prepare(
            "SELECT key,value FROM core_state WHERE domain='versions' ORDER BY key COLLATE BINARY",
        )?;
        let mut rows = serde_json::Map::new();
        for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (k, v) = r?;
            rows.insert(k, serde_json::from_str(&v)?);
        }
        rows
    };
    tx.commit()?;
    let origin = fs::canonicalize(original_path)?.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let origin = origin.to_lowercase();
    Ok(Some(crate::version_store::Incoming {
        origin,
        revision,
        rows,
    }))
}
fn sync_music_library_sqlite(
    db: &TwilightDb,
    path: &Path,view:&Path,
    report: &mut LegacySyncReport,
    versions: Option<&crate::version_store::Incoming>,
) -> DbResult<()> {
    // One read-only snapshot covers every domain. The dedicated writer may borrow
    // the source exclusively for streaming; no second snapshot or writable source is opened.
    let mut snapshot = open_legacy_sqlite_readonly(view)?;
    snapshot.execute_batch("BEGIN")?;
    let (mtime_ms, size) = file_mtime_size(path);
    let now = now_epoch_ms();

    sync_legacy_library_core(&snapshot, db, mtime_ms, size, now, report)?;
    sync_legacy_history(&snapshot, db, now)?;
    sync_legacy_catalog(&snapshot, path,db, now, report, versions)?;
    sync_legacy_ratings_and_preferences(&snapshot, db, now, report)?;
    sync_legacy_tags(&snapshot, path,db, now, report)?;
    sync_legacy_focus(&snapshot, db, now, report)?;
    sync_legacy_genres_from(&mut snapshot, path,db, now, report)?;
    sync_legacy_queues(&snapshot, path,db, now, report)?;
    snapshot.execute_batch("COMMIT")?;

    Ok(())
}

fn sync_legacy_library_core(
    legacy: &Connection,
    db: &TwilightDb,
    mtime_ms: i64,
    size: i64,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let has_tracks = table_exists(legacy, "tracks")?;
    let has_files = table_exists(legacy, "files")?;
    let has_cues = table_exists(legacy, "cue_definitions")?;
    if !has_tracks && !has_files && !has_cues {
        return Ok(());
    }

    let legacy_lib_rev = read_legacy_meta_i64(legacy, "library_revision")?.unwrap_or(0);
    let max_seq: i64 = if has_tracks {
        legacy.query_row("SELECT COALESCE(MAX(seq), 0) FROM tracks", [], |r| r.get(0))?
    } else {
        0
    };
    let track_count: i64 = if has_tracks {
        legacy.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?
    } else {
        0
    };
    let version_sum: i64 = if has_tracks {
        legacy.query_row("SELECT COALESCE(SUM(version), 0) FROM tracks", [], |r| {
            r.get(0)
        })?
    } else {
        0
    };
    let composite_fingerprint = format!(
        "audio{LEGACY_AUDIO_PROJECTION_VERSION}:{legacy_lib_rev}:{max_seq}:{track_count}:{version_sum}"
    );

    let wm = db.write(|tx| read_watermark(tx, "legacy_library"))?;
    repair_legacy_audio_projection(db, now)?;
    if wm.watermark_text == composite_fingerprint
        && wm.source_mtime_ms == mtime_ms
        && wm.source_size == size
        && !composite_fingerprint.is_empty()
    {
        return Ok(());
    }

    // Load physical files
    let mut files = Vec::new();
    let mut file_source_metadata = Vec::new();
    let mut file_paths_by_key: HashMap<String, String> = HashMap::new();
    if has_files {
        let has_identity: bool = legacy.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('files') WHERE name='identity')",
            [],
            |row| row.get(0),
        )?;
        let mut stmt = legacy.prepare(if has_identity {
            "SELECT file_key, file_path, audio_metadata, identity FROM files"
        } else {
            "SELECT file_key, file_path, audio_metadata, NULL AS identity FROM files"
        })?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })? {
            let (file_key, file_path, audio_meta_str, identity) = row?;
            file_source_metadata.push((file_key.clone(), identity.clone(), audio_meta_str.clone()));
            let identity: serde_json::Value = identity
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_default();
            file_paths_by_key.insert(file_key.clone(), file_path.clone());
            let meta_val: Option<serde_json::Value> = audio_meta_str
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?;
            let fsize = identity["size"]
                .as_i64()
                .or_else(|| meta_val.as_ref().and_then(|v| v["size"].as_i64()))
                .unwrap_or(0);
            let fmtime = identity["mtimeMs"]
                .as_f64()
                .or_else(|| meta_val.as_ref().and_then(|v| v["mtimeMs"].as_f64()))
                // Scanner indexes whole milliseconds; the exact source value is retained below.
                .map(|v| v.floor() as i64)
                .unwrap_or(0);
            let hash = meta_val
                .as_ref()
                .and_then(|v| v["contentHash"].as_str().map(str::to_string));
            let rg_track = meta_val.as_ref().and_then(|v| {
                v["replayGainTrackGainDb"]
                    .as_f64()
                    .or_else(|| v["replayGainTrackDb"].as_f64())
            });
            let rg_album = meta_val.as_ref().and_then(|v| {
                v["replayGainAlbumGainDb"]
                    .as_f64()
                    .or_else(|| v["replayGainAlbumDb"].as_f64())
            });
            let lufs = meta_val.as_ref().and_then(|v| v["lufsIntegrated"].as_f64());
            files.push(PhysicalFileInput {
                file_key,
                root_id: None,
                abs_path: file_path,
                size: fsize,
                mtime_ms: fmtime,
                content_hash: hash,
                replaygain_track_db: rg_track,
                replaygain_album_db: rg_album,
                lufs_integrated: lufs,
                true_peak_db: None,
                dynamic_range: None,
                missing_since: None,
            });
        }
    }

    // Load CUE sheets
    let mut cues = Vec::new();
    let mut cue_keys_by_path = HashMap::new();
    if has_cues {
        let mut stmt =
            legacy.prepare("SELECT cue_key, audio_key, definition FROM cue_definitions")?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (cue_key, audio_key, def_str) = row?;
            let def: serde_json::Value = serde_json::from_str(&def_str)?;
            let cue_path = def["identity"]["filePath"]
                .as_str()
                .or_else(|| def["cuePath"].as_str())
                .unwrap_or(&cue_key)
                .to_string();
            let content = def.get("definition").unwrap_or(&def);
            let track_count = content["tracks"]
                .as_array()
                .map(|a| a.len() as i64)
                .unwrap_or(0);
            cue_keys_by_path.insert(
                crate::identity::normalize_portable_library_path(&cue_path),
                cue_key.clone(),
            );
            cues.push(CueSheetInput {
                cue_key,
                audio_file_key: if audio_key.is_empty() {
                    None
                } else {
                    Some(audio_key)
                },
                cue_path,
                cue_mtime_ms: def["identity"]["mtimeMs"]
                    .as_f64()
                    .or_else(|| def["mtimeMs"].as_f64())
                    .map(|v| v.floor() as i64)
                    .unwrap_or(0),
                cue_hash: def["hash"].as_str().unwrap_or("").to_string(),
                encoding: content["encoding"].as_str().unwrap_or("utf-8").to_string(),
                raw_meta_json: def_str,
                track_count,
            });
        }
    }

    // Read previously synced legacy track versions so only changed/new/deleted tracks apply
    let previously_synced: HashMap<String, i64> = db.read(|conn| {
        let mut map = HashMap::new();
        let mut stmt = conn.prepare_cached(
            "SELECT t.id, COALESCE(CAST(json_extract(e.source_payload_json, '$.__legacyVersion') AS INTEGER), 0)
             FROM tracks t
             JOIN track_ext e ON e.track_id = t.id
             WHERE json_extract(e.source_payload_json, '$.__legacySynced') = 1",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (id, ver) = row?;
            map.insert(id, ver);
        }
        Ok(map)
    })?;

    let mut seen_legacy_ids: HashSet<String> = HashSet::new();
    let mut track_batch: Vec<TrackInput> = Vec::new();
    if has_tracks {
        let mut stmt = legacy
            .prepare("SELECT seq, id, file_key, version, payload FROM tracks ORDER BY seq ASC")?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })? {
            let (_seq, id, file_key, legacy_version, payload_str) = row?;
            seen_legacy_ids.insert(id.clone());
            if previously_synced.get(&id).copied() == Some(legacy_version) {
                continue;
            }
            let payload: serde_json::Value = serde_json::from_str(&payload_str)?;
            if !payload.is_object() {
                return Err(crate::DbError::Sync("原版歌曲 payload 不是对象".into()));
            }
            let file_path = payload["filePath"]
                .as_str()
                .map(str::to_string)
                .or_else(|| file_paths_by_key.get(&file_key).cloned())
                .unwrap_or_default();
            let mut wrapped_payload = payload.clone();
            if let Some(obj) = wrapped_payload.as_object_mut() {
                obj.insert("__legacySynced".to_string(), serde_json::json!(true));
                obj.insert(
                    "__legacyAudioProjection".to_string(),
                    LEGACY_AUDIO_PROJECTION_VERSION.into(),
                );
                obj.insert(
                    "__legacyVersion".to_string(),
                    serde_json::json!(legacy_version),
                );
            } else {
                wrapped_payload = serde_json::json!({
                    "__legacySynced": true,
                    "__legacyVersion": legacy_version,
                    "raw": payload,
                });
            }
            let audio = audio_projection(&payload, true);
            let sr = payload["sampleRate"].as_i64();

            track_batch.push(TrackInput {
                id,
                file_key,
                source: payload["source"].as_str().unwrap_or("local").to_string(),
                source_track_id: payload["ncmSongId"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| payload["ncmSongId"].as_i64().map(|n| n.to_string())),
                title: payload["title"].as_str().unwrap_or("").to_string(),
                artist: payload["artist"].as_str().unwrap_or("").to_string(),
                album: payload["album"].as_str().unwrap_or("").to_string(),
                album_artist: payload["albumArtist"].as_str().unwrap_or("").to_string(),
                album_id: payload["albumId"].as_str().map(str::to_string),
                genre: payload["genre"].as_str().unwrap_or("").to_string(),
                composer: payload["composer"].as_str().unwrap_or("").to_string(),
                year: payload["year"].as_i64(),
                release_date: payload["releaseDate"].as_str().map(str::to_string),
                track_number: payload["trackNumber"].as_i64(),
                disc_number: payload["discNumber"].as_i64(),
                duration: payload["duration"].as_f64().unwrap_or(0.0),
                sample_rate: sr,
                bits_per_sample: audio.bit_depth,
                channels: payload["channels"].as_i64(),
                bitrate: payload["bitrate"].as_i64(),
                codec: audio.codec,
                is_lossless: audio.lossless,
                is_hi_res: audio.hi_res,
                cue_sheet_key: payload["cueSheetKey"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| {
                        payload["cueSheetPath"].as_str().and_then(|path| {
                            cue_keys_by_path
                                .get(&crate::identity::normalize_portable_library_path(path))
                                .cloned()
                        })
                    }),
                cue_track_no: payload["cueTrackNo"].as_i64().or_else(|| {
                    payload
                        .get("cueRange")
                        .and_then(|_| payload["trackNumber"].as_i64())
                }),
                cue_start_sec: audio.cue_start,
                cue_end_sec: audio.cue_end,
                sacd_iso_track: payload["sacdIsoTrack"].as_i64(),
                file_path,
                cover_ref: payload["cover"].as_str().map(str::to_string),
                cover_source: payload["coverSource"].as_str().map(str::to_string),
                lyrics_path: payload["lyricsPath"].as_str().map(str::to_string),
                added_at: payload["addedAt"].as_i64().unwrap_or(now),
                play_count: payload["playCount"].as_i64().unwrap_or(0),
                last_played_at: payload["lastPlayedAt"].as_i64().unwrap_or(0),
                is_favorite: payload["isFavorite"].as_bool().unwrap_or(false),
                rating_steps: None,
                replaygain_json: payload.get("replayGain").map(|v| v.to_string()),
                cue_meta_json: payload
                    .get("cueRange")
                    .or_else(|| payload.get("cueMeta"))
                    .map(|v| v.to_string()),
                external_urls_json: payload.get("externalUrls").map(|v| v.to_string()),
                extra_tags_json: payload.get("extraTags").map(|v| v.to_string()),
                source_payload_json: Some(wrapped_payload.to_string()),
            });
        }
    }

    let removed_ids: Vec<String> = previously_synced
        .keys()
        .filter(|id| !seen_legacy_ids.contains(*id))
        .cloned()
        .collect();

    db.write(|tx| {
        if !files.is_empty() {
            upsert_physical_files_tx(tx, &files, now)?;
            let mut statement=tx.prepare("UPDATE physical_files SET source_identity_json=?2,source_metadata_json=?3 WHERE file_key=?1")?;
            for (key,identity,metadata) in &file_source_metadata {statement.execute(params![key,identity,metadata])?;}
        }
        if !cues.is_empty() {
            upsert_cue_sheets_tx(tx, &cues, now)?;
        }
        if !track_batch.is_empty() {
            upsert_tracks_tx(tx, &track_batch, now, false)?;
        }
        if !removed_ids.is_empty() {
            let mut del = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
            for id in &removed_ids {
                del.execute(params![id])?;
            }
        }
        if !track_batch.is_empty() || !removed_ids.is_empty() {
            // Re-apply local preference and rating mirrors onto updated/inserted tracks so
            // stale track payloads (`"isFavorite": true`) cannot revive cleared/banned favorites.
            tx.execute(
                "UPDATE tracks SET is_favorite = COALESCE(
                    (SELECT CASE WHEN p.state = 'favorite' THEN 1 ELSE 0 END
                     FROM personal_preference_values p
                     WHERE json_extract(p.target_key, '$[1]') IN ('recording','track')
                       AND json_extract(p.target_key, '$[2]') IN (tracks.id,tracks.recording_key,tracks.logical_track_key)
                     ORDER BY p.updated_at DESC LIMIT 1),
                    tracks.is_favorite
                 )",
                [],
            )?;
            tx.execute(
                "UPDATE tracks SET rating_steps = COALESCE(
                    (SELECT p.steps FROM personal_rating_values p
                     WHERE json_extract(p.target_key, '$[1]') IN ('recording','track')
                       AND json_extract(p.target_key, '$[2]') IN (tracks.id,tracks.recording_key,tracks.logical_track_key)
                     ORDER BY p.updated_at DESC LIMIT 1),
                    rating_steps
                 )",
                [],
            )?;
            rebuild_all_collections_tx(tx, now)?;
        }
        write_watermark(
            tx,
            "legacy_library",
            &WatermarkRecord {
                watermark_revision: legacy_lib_rev,
                watermark_ms: now,
                watermark_text: composite_fingerprint,
                source_mtime_ms: mtime_ms,
                source_size: size,
            },
            now,
        )?;
        Ok(())
    })?;

    report.files_synced += files.len();
    report.cues_synced += cues.len();
    report.tracks_synced += track_batch.len();
    report.tracks_removed += removed_ids.len();
    Ok(())
}

#[derive(Clone, PartialEq)]
pub(crate) struct LegacyAudioProjection {
    pub(crate) codec: String,
    pub(crate) bit_depth: Option<i64>,
    pub(crate) lossless: bool,
    pub(crate) hi_res: bool,
    pub(crate) cue_start: Option<f64>,
    pub(crate) cue_end: Option<f64>,
}

pub(crate) fn audio_projection(value: &serde_json::Value, current: bool) -> LegacyAudioProjection {
    let codec = (current.then(|| value["format"].as_str()).flatten())
        .or_else(|| value["codec"].as_str())
        .unwrap_or("")
        .to_owned();
    let bit_depth = (current.then(|| value["bitDepth"].as_i64()).flatten())
        .or_else(|| value["bitsPerSample"].as_i64());
    let lossless = value["isLossless"].as_bool().unwrap_or_else(|| {
        matches!(
            codec.to_uppercase().as_str(),
            "FLAC" | "ALAC" | "WAV" | "AIFF" | "APE" | "WV" | "DSD" | "DFF" | "DSF"
        ) || (current && matches!(codec.to_uppercase().as_str(), "WAVE" | "AIF" | "MQA"))
    });
    LegacyAudioProjection {
        codec,
        bit_depth,
        lossless,
        hi_res: value["isHiRes"].as_bool().unwrap_or_else(|| {
            lossless
                && (value["sampleRate"].as_i64().unwrap_or(0) > 48_000
                    || bit_depth.unwrap_or(16) >= 24)
        }),
        cue_start: current
            .then(|| value["cueRange"]["startSeconds"].as_f64())
            .flatten()
            .or_else(|| value["cueStart"].as_f64()),
        cue_end: current
            .then(|| value["cueRange"]["endSeconds"].as_f64())
            .flatten()
            .or_else(|| value["cueEnd"].as_f64()),
    }
}

/// Repair only fields still equal to the previous import's projection, before watermark fast-exit.
/// The retained source payload is the baseline; no source update or unrelated local edit is applied.
fn repair_legacy_audio_projection(db: &TwilightDb, now: i64) -> DbResult<()> {
    db.write(|tx| {
        let rows = {
            let mut read = tx.prepare("SELECT t.id,e.source_payload_json,t.codec,t.bits_per_sample,t.is_lossless,t.is_hi_res,t.cue_start_sec,t.cue_end_sec FROM tracks t JOIN track_ext e ON e.track_id=t.id WHERE json_extract(e.source_payload_json,'$.__legacySynced')=1 AND COALESCE(json_extract(e.source_payload_json,'$.__legacyAudioProjection'),0)<2")?;
            read.query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?, LegacyAudioProjection {
                codec:r.get(2)?, bit_depth:r.get(3)?, lossless:r.get(4)?, hi_res:r.get(5)?, cue_start:r.get(6)?, cue_end:r.get(7)?,
            })))?.collect::<Result<Vec<_>,_>>()?
        };
        let mut changed = false;
        for (id, raw, original) in rows {
            let mut payload:serde_json::Value = serde_json::from_str(&raw)?;
            let old = audio_projection(&payload, false);
            let next = audio_projection(&payload, true);
            let mut repaired = original.clone();
            if original.codec == old.codec { repaired.codec = next.codec; }
            if original.bit_depth == old.bit_depth { repaired.bit_depth = next.bit_depth; }
            if original.codec == old.codec && original.bit_depth == old.bit_depth {
                if original.lossless == old.lossless { repaired.lossless = next.lossless; }
                if original.hi_res == old.hi_res { repaired.hi_res = next.hi_res; }
            }
            if original.cue_start == old.cue_start && original.cue_end == old.cue_end {
                repaired.cue_start = next.cue_start;
                repaired.cue_end = next.cue_end;
            }
            if repaired != original {
                tx.execute("UPDATE tracks SET codec=?2,bits_per_sample=?3,is_lossless=?4,is_hi_res=?5,cue_start_sec=?6,cue_end_sec=?7 WHERE id=?1",params![id,repaired.codec,repaired.bit_depth,repaired.lossless,repaired.hi_res,repaired.cue_start,repaired.cue_end])?;
                changed = true;
            }
            payload["__legacyAudioProjection"] = LEGACY_AUDIO_PROJECTION_VERSION.into();
            tx.execute("UPDATE track_ext SET source_payload_json=?2 WHERE track_id=?1",params![id,payload.to_string()])?;
        }
        if changed {
            crate::library::bump_browse_revision_tx(tx,"metadata",now)?;
            rebuild_all_collections_tx(tx, now)?;
        }
        Ok(())
    })
}

fn sync_legacy_history(legacy: &Connection, db: &TwilightDb, now: i64) -> DbResult<()> {
    if !table_exists(legacy, "library_history")? {
        return Ok(());
    }
    let rev = read_legacy_meta_i64(legacy, "history_revision")?.unwrap_or(0);
    let wm = db.write(|tx| read_watermark(tx, "legacy_history"))?;
    let mut rows = Vec::new();
    let mut stmt = legacy.prepare("SELECT id, last_played FROM library_history")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))? {
        let (id, lp) = row?;
        let lp_ms = if lp < 1e11 {
            (lp * 1000.0) as i64
        } else {
            lp as i64
        };
        rows.push((id, lp_ms));
    }
    if rev != 0 && rev == wm.watermark_revision && rows.len() as i64 == wm.watermark_ms {
        return Ok(());
    }
    db.write(|tx| {
        let mut upd = tx.prepare_cached(
            "UPDATE tracks SET last_played_at = MAX(last_played_at, ?1) WHERE id = ?2",
        )?;
        for (id, lp) in &rows {
            upd.execute(params![lp, id])?;
        }
        drop(upd);
        write_watermark(
            tx,
            "legacy_history",
            &WatermarkRecord {
                watermark_revision: rev,
                watermark_ms: rows.len() as i64,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )?;
        Ok(())
    })
}

fn sync_legacy_catalog(
    legacy: &Connection,source:&Path,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
    versions: Option<&crate::version_store::Incoming>,
) -> DbResult<()> {
    if !table_exists(legacy, "catalog_state")? || !table_exists(legacy, "catalog_entities")? {
        if let Some(src) = versions {
            report.json_domains_synced +=
                usize::from(db.write(|tx| crate::version_store::import_tx(tx, src, now))?);
        }
        return Ok(());
    }
    let origin = fs::canonicalize(source)?
    .parent()
    .ok_or_else(|| crate::DbError::Sync("原版目录路径无父目录".into()))?
    .to_string_lossy()
    .replace('\\', "/")
    .to_lowercase();
    sync_catalog_with_origin(legacy, db, &origin, now, report, versions, None)
}

pub(crate) fn apply_completed_catalog(db: &TwilightDb, report: &crate::legacy_offline::OfflineCatalogReport) -> DbResult<()> {
    let mut source = open_legacy_sqlite_readonly(&report.snapshot)?;
    let tx = source.transaction()?;
    sync_catalog_with_origin(&tx, db, &report.origin, now_epoch_ms(), &mut LegacySyncReport::default(), None, Some(report))?;
    tx.commit()?;
    Ok(())
}

fn sync_catalog_with_origin(
    legacy: &Connection, db: &TwilightDb, origin: &str, now: i64,
    report: &mut LegacySyncReport, versions: Option<&crate::version_store::Incoming>,
    offline: Option<&crate::legacy_offline::OfflineCatalogReport>,
) -> DbResult<()> {
    let (native_changed, versions_read) =
        crate::catalog_migration::migrate(legacy, db, origin, now, versions, offline)?;
    report.json_domains_synced += usize::from(versions_read);
    let rev_str: Option<String> = legacy
        .query_row(
            "SELECT value FROM catalog_state WHERE key = 'revision'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let rev = rev_str.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let wm = db.write(|tx| read_watermark(tx, "legacy_catalog"))?;
    let entity_count: i64 =
        legacy.query_row("SELECT COUNT(*) FROM catalog_entities", [], |r| r.get(0))?;
    if native_changed == 0
        && rev != 0
        && rev == wm.watermark_revision
        && entity_count == wm.watermark_ms
    {
        return Ok(());
    }

    let mut entities = Vec::new();
    let mut estmt =
        legacy.prepare("SELECT id, kind, title, artist, identity FROM catalog_entities")?;
    for row in estmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })? {
        entities.push(row?);
    }

    let mut sources = Vec::new();
    if table_exists(legacy, "catalog_sources")? {
        let mut sstmt = legacy.prepare(
            "SELECT id, source_key, provider, track_id, recording_id, release_id, payload FROM catalog_sources",
        )?;
        for row in sstmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })? {
            sources.push(row?);
        }
    }

    let mut versions = Vec::new();
    if table_exists(legacy, "catalog_versions")? {
        let mut vstmt = legacy.prepare(
            "SELECT scope, id, entity_id, label, preferred_source FROM catalog_versions",
        )?;
        for row in vstmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })? {
            versions.push(row?);
        }
    }

    let total_items = entities.len() + sources.len() + versions.len();
    db.write(|tx| {
        let mut rec_ins = tx.prepare_cached(
            "INSERT INTO catalog_recordings(id, title, artist_credit, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, artist_credit = excluded.artist_credit, updated_at = excluded.updated_at",
        )?;
        let mut rel_ins = tx.prepare_cached(
            "INSERT INTO catalog_releases(id, title, artist_credit, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, artist_credit = excluded.artist_credit, updated_at = excluded.updated_at",
        )?;
        let mut art_ins = tx.prepare_cached(
            "INSERT INTO catalog_artists(id, name, sort_name, payload_json, updated_at)
             VALUES (?1, ?2, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at",
        )?;
        let mut wrk_ins = tx.prepare_cached(
            "INSERT INTO catalog_works(id, title, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, updated_at = excluded.updated_at",
        )?;

        for (id, kind, title, artist, identity) in &entities {
            let meta = serde_json::json!({ "identity": identity }).to_string();
            match kind.as_str() {
                "release" => {
                    rel_ins.execute(params![id, title, artist, meta, now])?;
                }
                "artist" => {
                    art_ins.execute(params![id, title, meta, now])?;
                }
                "work" => {
                    wrk_ins.execute(params![id, title, meta, now])?;
                }
                "recording" => {
                    rec_ins.execute(params![id, title, artist, meta, now])?;
                }
                "album_project" => {}
                _=>return Err(crate::DbError::Sync(format!("不支持的目录实体类型：{kind}"))),
            }
        }
        drop(rec_ins);
        drop(rel_ins);
        drop(art_ins);
        drop(wrk_ins);

        let mut bind_ins = tx.prepare_cached(
            "INSERT INTO catalog_track_bindings(track_id, recording_id, release_id, confidence, method, updated_at)
             VALUES (
                ?1,
                (SELECT id FROM catalog_recordings WHERE id = ?2),
                (SELECT id FROM catalog_releases WHERE id = ?3),
                1.0, ?4, ?5
             )
             ON CONFLICT(track_id) DO UPDATE SET
                recording_id = COALESCE(excluded.recording_id, catalog_track_bindings.recording_id),
                release_id = COALESCE(excluded.release_id, catalog_track_bindings.release_id),
                updated_at = excluded.updated_at",
        )?;
        let mut ces_ins = tx.prepare_cached(
            "INSERT OR IGNORE INTO catalog_entity_sources(entity_kind, entity_id, source, source_entity_id, confidence, payload_json, updated_at)
             VALUES ('recording', ?1, ?2, ?3, 1.0, ?4, ?5)",
        )?;
        for (sid, _skey, provider, track_id, rec_id, rel_id, payload) in &sources {
            bind_ins.execute(params![track_id, rec_id, rel_id, provider, now])?;
            ces_ins.execute(params![rec_id, provider, sid, payload, now])?;
        }
        drop(bind_ins);
        drop(ces_ins);

        let mut vg_ins = tx.prepare_cached(
            "INSERT INTO version_groups(group_id, recording_key, primary_source_key, selection_mode, title, artist, updated_at)
             VALUES (?1, ?2, ?3, 'manual', ?4, '', ?5)
             ON CONFLICT(recording_key) DO UPDATE SET
                primary_source_key = COALESCE(excluded.primary_source_key, version_groups.primary_source_key),
                updated_at = excluded.updated_at",
        )?;
        for (scope, vid, eid, label, pref_src) in &versions {
            vg_ins.execute(params![
                format!("{scope}:{vid}"),
                format!("{scope}:{eid}"),
                pref_src,
                label,
                now,
            ])?;
        }
        drop(vg_ins);

        write_watermark(
            tx,
            "legacy_catalog",
            &WatermarkRecord {
                watermark_revision: rev,
                watermark_ms: entity_count,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )?;
        Ok(())
    })?;

    report.catalog_items_synced += total_items;
    Ok(())
}

fn sync_legacy_ratings_and_preferences(
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    // Ratings
    if table_exists(legacy, "personal_rating_values")? {
        let rev: i64 = if table_exists(legacy, "personal_ratings_state")? {
            legacy
                .query_row(
                    "SELECT revision FROM personal_ratings_state WHERE profile_id = 'default'",
                    [],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0)
        } else {
            0
        };
        let mut ratings = Vec::new();
        let mut stmt = legacy.prepare(
            "SELECT target_key, kind, steps, revision, updated_at FROM personal_rating_values WHERE profile_id = 'default'",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })? {
            ratings.push(row?);
        }
        let wm = db.write(|tx| read_watermark(tx, "legacy_ratings"))?;
        if wm.watermark_text != "history-v1"
            || rev == 0
            || rev != wm.watermark_revision
            || ratings.len() as i64 != wm.watermark_ms
        {
            // v7 imported only the latest value. Read source receipts even when its revision
            // has not changed since the v7 import; never synthesize a receipt from a value.
            let unchanged_v7_source = wm.watermark_text.is_empty()
                && wm.watermark_revision == rev
                && rev > 0
                && wm.watermark_ms == ratings.len() as i64;
            let history = if table_exists(legacy, "personal_rating_history")? {
                crate::personal_import::Domain::Rating.read_history(legacy)?
            } else {
                Vec::new()
            };
            let applied = db.write(|tx| {
                let mut count = 0usize;
                let mut ins = tx.prepare_cached(
                    "INSERT INTO personal_rating_values(target_key, steps, updated_at, revision)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(target_key) DO UPDATE SET
                        steps = CASE WHEN excluded.updated_at >= personal_rating_values.updated_at THEN excluded.steps ELSE personal_rating_values.steps END,
                        updated_at = MAX(personal_rating_values.updated_at, excluded.updated_at),
                        revision = MAX(personal_rating_values.revision, excluded.revision)",
                )?;
                let mut mirror = tx.prepare_cached(
                    "UPDATE tracks SET rating_steps = (SELECT steps FROM personal_rating_values WHERE target_key = ?1)
                     WHERE id = ?2 OR recording_key = ?2 OR logical_track_key = ?2",
                )?;
                for (tkey, kind, steps, rrev, uat) in &ratings {
                    if kind == "release" {
                        count += usize::from(crate::personal_import::Domain::Rating.apply_release(tx, tkey, (*steps).into(), *rrev, *uat, unchanged_v7_source)?);
                        continue;
                    }
                    ins.execute(params![tkey, steps, uat, rrev])?;
                    if let Ok(arr) = serde_json::from_str::<Vec<String>>(tkey)
                        && let Some(entity_id) = arr.get(2)
                    {
                        mirror.execute(params![tkey, entity_id])?;
                    }
                    count += 1;
                }
                drop(ins);
                drop(mirror);
                crate::personal_import::Domain::Rating.append_history(tx, &history, unchanged_v7_source)?;
                write_watermark(
                    tx,
                    "legacy_ratings",
                    &WatermarkRecord {
                        watermark_revision: rev,
                        watermark_ms: ratings.len() as i64,
                        watermark_text: "history-v1".into(),
                        source_mtime_ms: 0,
                        source_size: 0,
                    },
                    now,
                )?;
                Ok(count)
            })?;
            report.ratings_synced += applied;
        }
    }

    // Preferences + personal_preference_playlists envelope
    if table_exists(legacy, "personal_preference_values")? {
        let rev: i64 = if table_exists(legacy, "personal_preferences_state")? {
            legacy
                .query_row(
                    "SELECT revision FROM personal_preferences_state WHERE profile_id = 'default'",
                    [],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0)
        } else {
            0
        };
        let mut prefs = Vec::new();
        let mut stmt = legacy.prepare(
            "SELECT target_key, kind, state, revision, updated_at FROM personal_preference_values WHERE profile_id = 'default'",
        )?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })? {
            prefs.push(row?);
        }

        let wm = db.write(|tx| read_watermark(tx, "legacy_preferences"))?;
        let same_source_revision =
            rev > 0 && rev == wm.watermark_revision && prefs.len() as i64 == wm.watermark_ms;
        if !same_source_revision || wm.watermark_text != "history-v1" {
            let unchanged_v9_source = same_source_revision && wm.watermark_text.is_empty();
            let domain = crate::personal_import::Domain::Preference;
            let history = if table_exists(legacy, "personal_preference_history")? {
                domain.read_history(legacy)?
            } else {
                Vec::new()
            };
            let p_cnt = db.write(|tx| {
                let mut count = 0usize;
                let mut ins = tx.prepare_cached(
                    "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(target_key) DO UPDATE SET
                        state = CASE WHEN excluded.updated_at >= personal_preference_values.updated_at THEN excluded.state ELSE personal_preference_values.state END,
                        updated_at = MAX(personal_preference_values.updated_at, excluded.updated_at),
                        revision = MAX(personal_preference_values.revision, excluded.revision)",
                )?;
                let mut mirror = tx.prepare_cached(
                    "UPDATE tracks SET is_favorite = COALESCE(
                        (SELECT CASE WHEN state = 'favorite' THEN 1 ELSE 0 END FROM personal_preference_values WHERE target_key = ?1),
                        0
                     ) WHERE id = ?2 OR recording_key = ?2 OR logical_track_key = ?2",
                )?;
                for (tkey, kind, state_str, prev, uat) in &prefs {
                    if kind=="release" {
                        if !matches!(state_str.as_str(),"favorite"|"ban"|"none"){return Err(crate::DbError::Sync("原始发行偏好状态无效".into()))}
                        count+=usize::from(domain.apply_release(tx,tkey,state_str.clone().into(),*prev,*uat,unchanged_v9_source)?);
                        continue;
                    }
                    let st = PreferenceState::parse(state_str);
                    ins.execute(params![tkey, st.as_str(), uat, prev])?;
                    if matches!(kind.as_str(),"recording"|"track") && let Ok(arr) = serde_json::from_str::<Vec<String>>(tkey)
                        && let Some(entity_id) = arr.get(2)
                    {
                        mirror.execute(params![tkey, entity_id])?;
                    }
                    count += 1;
                }
                drop(ins);
                drop(mirror);
                domain.append_history(tx,&history,unchanged_v9_source)?;

                write_watermark(
                    tx,
                    "legacy_preferences",
                    &WatermarkRecord {
                        watermark_revision: rev,
                        watermark_ms: prefs.len() as i64,
                        watermark_text: "history-v1".into(),
                        source_mtime_ms: 0,
                        source_size: 0,
                    },
                    now,
                )?;
                Ok(count)
            })?;
            report.preferences_synced += p_cnt;
        }
    }

    Ok(())
}

#[path = "legacy_tags.rs"]
mod legacy_tags;
use legacy_tags::sync_legacy_tags;

fn sync_legacy_focus(
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "personal_focus_queries")? {
        return Ok(());
    }
    let rev: i64 = if table_exists(legacy, "personal_focus_state")? {
        legacy
            .query_row(
                "SELECT revision FROM personal_focus_state WHERE profile_id = 'default'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0)
    } else {
        0
    };
    let mut rows = Vec::new();
    let mut stmt = legacy.prepare(
        "SELECT id, name, query, updated_at FROM personal_focus_queries WHERE profile_id = 'default'",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })? {
        rows.push(row?);
    }
    let wm = db.write(|tx| read_watermark(tx, "legacy_focus"))?;
    if rev != 0 && rev == wm.watermark_revision && rows.len() as i64 == wm.watermark_ms {
        return Ok(());
    }

    db.write(|tx| {
        let mut ins = tx.prepare_cached(
            "INSERT INTO personal_focus_presets(id, name, description, ast_json, sort_order, is_pinned, created_at, updated_at)
             VALUES (?1, ?2, '', ?3, 0, 0, ?4, ?4)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                ast_json = excluded.ast_json,
                updated_at = MAX(personal_focus_presets.updated_at, excluded.updated_at)",
        )?;
        for (id, name, query_json, uat) in &rows {
            ins.execute(params![id, name, query_json, uat])?;
        }
        drop(ins);
        write_watermark(
            tx,
            "legacy_focus",
            &WatermarkRecord {
                watermark_revision: rev,
                watermark_ms: rows.len() as i64,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )?;
        Ok(())
    })?;

    report.focus_presets_synced += rows.len();
    Ok(())
}

#[path = "legacy_genres.rs"]
mod legacy_genres;
use legacy_genres::sync_legacy_genres_from;

fn sync_legacy_queues(
    legacy: &Connection,source:&Path,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let origin = fs::canonicalize(source)?
    .parent()
    .ok_or_else(|| crate::DbError::Sync("原队列路径无父目录".into()))?
    .to_string_lossy()
    .replace('\\', "/")
    .to_lowercase();
    report.queues_synced += crate::queue_migration::migrate(legacy, db, &origin, now)?;
    Ok(())
}

fn sync_core_state_sqlite(
    db: &TwilightDb,
    path: &Path,view:&Path,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let core = open_legacy_sqlite_readonly(view)?;
    if !table_exists(&core, "core_domain_revisions")? || !table_exists(&core, "core_state")? {
        return Ok(());
    }
    let now = now_epoch_ms();
    let (mtime_ms, size) = file_mtime_size(path);

    let mut domain_revs: HashMap<String, i64> = HashMap::new();
    let mut rstmt = core.prepare("SELECT domain, revision FROM core_domain_revisions")?;
    for row in rstmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (d, rev) = row?;
        domain_revs.insert(d, rev);
    }

    // Listening Track Stats (MONOTONIC MAX MERGE)
    if let Some(&tr_rev) = domain_revs.get("statistics-tracks") {
        let wm = db.write(|tx| read_watermark(tx, "core_statistics_tracks"))?;
        if tr_rev != wm.watermark_revision || wm.source_mtime_ms != mtime_ms {
            let mut rows = Vec::new();
            let mut stmt = core
                .prepare("SELECT key, value FROM core_state WHERE domain = 'statistics-tracks'")?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                rows.push(row?);
            }
            db.write(|tx| {
                let mut ins = tx.prepare_cached(
                    "INSERT INTO listening_track_stats(
                        stat_key, title, artist, cover, cover_source, seconds, plays, skips, completions,
                        first_played_at, last_played_at, source_ids_json, track_snapshot_json, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                     ON CONFLICT(stat_key) DO UPDATE SET
                        title = COALESCE(NULLIF(excluded.title, ''), listening_track_stats.title),
                        artist = COALESCE(NULLIF(excluded.artist, ''), listening_track_stats.artist),
                        cover = COALESCE(excluded.cover, listening_track_stats.cover),
                        cover_source = COALESCE(excluded.cover_source, listening_track_stats.cover_source),
                        seconds = MAX(listening_track_stats.seconds, excluded.seconds),
                        plays = MAX(listening_track_stats.plays, excluded.plays),
                        skips = MAX(listening_track_stats.skips, excluded.skips),
                        completions = MAX(listening_track_stats.completions, excluded.completions),
                        first_played_at = CASE
                            WHEN listening_track_stats.first_played_at = 0 THEN excluded.first_played_at
                            WHEN excluded.first_played_at = 0 THEN listening_track_stats.first_played_at
                            ELSE MIN(listening_track_stats.first_played_at, excluded.first_played_at)
                        END,
                        last_played_at = MAX(listening_track_stats.last_played_at, excluded.last_played_at),
                        source_ids_json = excluded.source_ids_json,
                        track_snapshot_json = COALESCE(excluded.track_snapshot_json, listening_track_stats.track_snapshot_json),
                        updated_at = excluded.updated_at",
                )?;
                for (stat_key, json_str) in &rows {
                    let v: serde_json::Value = serde_json::from_str(json_str).unwrap_or_default();
                    ins.execute(params![
                        stat_key,
                        v["title"].as_str().unwrap_or(""),
                        v["artist"].as_str().unwrap_or(""),
                        v["cover"].as_str(),
                        v["coverSource"].as_str(),
                        v["seconds"].as_f64().unwrap_or(0.0),
                        v["plays"].as_i64().unwrap_or(0),
                        v["skips"].as_i64().unwrap_or(0),
                        v["completions"].as_i64().unwrap_or(0),
                        v["firstPlayed"].as_i64().unwrap_or(0),
                        v["lastPlayed"].as_i64().unwrap_or(0),
                        v.get("sourceIds").map(|s| s.to_string()).unwrap_or_else(|| "[]".to_string()),
                        v.get("track").filter(|t| !t.is_null()).map(|t| t.to_string()),
                        now,
                    ])?;
                }
                drop(ins);
                write_watermark(
                    tx,
                    "core_statistics_tracks",
                    &WatermarkRecord {
                        watermark_revision: tr_rev,
                        watermark_ms: rows.len() as i64,
                        watermark_text: String::new(),
                        source_mtime_ms: mtime_ms,
                        source_size: size,
                    },
                    now,
                )?;
                Ok(())
            })?;
            report.listening_stats_synced += rows.len();
        }
    }

    // Listening Daily Stats (MONOTONIC MAX MERGE)
    if let Some(&day_rev) = domain_revs.get("statistics-days") {
        let wm = db.write(|tx| read_watermark(tx, "core_statistics_days"))?;
        if day_rev != wm.watermark_revision || wm.source_mtime_ms != mtime_ms {
            let mut rows = Vec::new();
            let mut stmt =
                core.prepare("SELECT key, value FROM core_state WHERE domain = 'statistics-days'")?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                rows.push(row?);
            }
            let mut merged_count = 0usize;
            db.write(|tx| {
                let mut ins = tx.prepare_cached(
                    "INSERT INTO listening_daily_stats(day_key, stat_key, seconds, plays, skips, completions, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(day_key, stat_key) DO UPDATE SET
                        seconds = MAX(listening_daily_stats.seconds, excluded.seconds),
                        plays = MAX(listening_daily_stats.plays, excluded.plays),
                        skips = MAX(listening_daily_stats.skips, excluded.skips),
                        completions = MAX(listening_daily_stats.completions, excluded.completions),
                        updated_at = excluded.updated_at",
                )?;
                for (day_key, json_str) in &rows {
                    let v: serde_json::Value = serde_json::from_str(json_str).unwrap_or_default();
                    if let Some(tracks_obj) = v.get("tracks").and_then(|t| t.as_object()) {
                        for (skey, entry) in tracks_obj {
                            ins.execute(params![
                                day_key,
                                skey,
                                entry["seconds"].as_f64().unwrap_or(0.0),
                                entry["plays"].as_i64().unwrap_or(0),
                                entry["skips"].as_i64().unwrap_or(0),
                                entry["completions"].as_i64().unwrap_or(0),
                                now,
                            ])?;
                            merged_count += 1;
                        }
                    } else if let Some(total_sec) = v["seconds"].as_f64() {
                        ins.execute(params![
                            day_key,
                            "__day_total__",
                            total_sec,
                            v["plays"].as_i64().unwrap_or(0),
                            v["skips"].as_i64().unwrap_or(0),
                            v["completions"].as_i64().unwrap_or(0),
                            now,
                        ])?;
                        merged_count += 1;
                    }
                }
                drop(ins);
                write_watermark(
                    tx,
                    "core_statistics_days",
                    &WatermarkRecord {
                        watermark_revision: day_rev,
                        watermark_ms: merged_count as i64,
                        watermark_text: String::new(),
                        source_mtime_ms: mtime_ms,
                        source_size: size,
                    },
                    now,
                )?;
                Ok(())
            })?;
            report.listening_stats_synced += merged_count;
        }
    }

    // Version rows are reconciled atomically with catalog bindings above.
    for domain in ["inbox", "podcast-preferences", "eq-preferences"] {
        let Some(&rev) = domain_revs.get(domain) else {
            continue;
        };
        let wm_key = format!("core_{domain}");
        let wm = db.write(|tx| read_watermark(tx, &wm_key))?;
        if rev == wm.watermark_revision && mtime_ms == wm.source_mtime_ms {
            continue;
        }
        let mut stmt = core.prepare("SELECT key, value FROM core_state WHERE domain = ?1")?;
        let mut map = serde_json::Map::new();
        for row in stmt.query_map(params![domain], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (k, v) = row?;
            let parsed = serde_json::from_str::<serde_json::Value>(&v)
                .unwrap_or_else(|_| serde_json::Value::String(v));
            map.insert(k, parsed);
        }
        let payload = serde_json::Value::Object(map).to_string();
        db.write(|tx| {
            tx.execute(
                "INSERT INTO app_kv_domains(domain, revision, payload_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(domain) DO UPDATE SET
                    revision = MAX(app_kv_domains.revision, excluded.revision),
                    payload_json = excluded.payload_json,
                    updated_at = excluded.updated_at",
                params![format!("core:{domain}"), rev, payload, now],
            )?;
            write_watermark(
                tx,
                &wm_key,
                &WatermarkRecord {
                    watermark_revision: rev,
                    watermark_ms: now,
                    watermark_text: String::new(),
                    source_mtime_ms: mtime_ms,
                    source_size: size,
                },
                now,
            )?;
            Ok(())
        })?;
        report.json_domains_synced += 1;
    }

    Ok(())
}

fn sync_legacy_json_files(
    db: &TwilightDb,
    root: &Path,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let now = now_epoch_ms();
    let candidates: &[(&str, &str)] = &[
        ("settings.json", "settings"),
        ("playback-session.json", "playback_session"),
        ("playback-queue.json", "playback_queue"),
        ("radio-stations.json", "radio_stations"),
        ("podcast-subscriptions.json", "podcast_subscriptions"),
        ("themes.json", "themes"),
        ("network-sources/profiles.json", "network_sources_profiles"),
        ("network-sources/library.json", "network_sources_library"),
        ("lyrics-management.json", "lyrics_management"),
        ("playback-bookmarks.json", "playback_bookmarks"),
        ("playlists.json", "legacy_playlists_json"),
    ];

    for (rel_path, domain) in candidates {
        let full_path = root.join(rel_path);
        if !full_path.is_file() {
            continue;
        }
        let (mtime_ms, size) = file_mtime_size(&full_path);
        let wm_key = format!("json_{domain}");
        let wm = db.write(|tx| read_watermark(tx, &wm_key))?;
        if wm.source_mtime_ms == mtime_ms && wm.source_size == size && mtime_ms != 0 {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&full_path) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };

        // Always store raw JSON domain snapshot in `app_kv_domains`
        db.write(|tx| {
            tx.execute(
                "INSERT INTO app_kv_domains(domain, revision, payload_json, updated_at)
                 VALUES (?1, 1, ?2, ?3)
                 ON CONFLICT(domain) DO UPDATE SET
                    revision = app_kv_domains.revision + 1,
                    payload_json = excluded.payload_json,
                    updated_at = excluded.updated_at",
                params![domain, raw, now],
            )?;

            // Domain-specific normalization for playlists / bookmarks / lyrics overrides
            match *domain {
                "playback_bookmarks" => crate::bookmark_document::merge_pending(tx)?,
                "lyrics_management" => {
                    let obj = parsed
                        .get("overrides")
                        .and_then(|o| o.as_object())
                        .or_else(|| parsed.as_object());
                    if let Some(map) = obj {
                        let mut ins = tx.prepare_cached(
                            "INSERT INTO lyrics_overrides(track_id, lrc_path, offset_ms, format, inline_text, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                             ON CONFLICT(track_id) DO UPDATE SET
                                lrc_path = COALESCE(excluded.lrc_path, lyrics_overrides.lrc_path),
                                offset_ms = excluded.offset_ms,
                                format = excluded.format,
                                inline_text = COALESCE(excluded.inline_text, lyrics_overrides.inline_text),
                                updated_at = MAX(lyrics_overrides.updated_at, excluded.updated_at)",
                        )?;
                        for (tid, entry) in map {
                            if !entry.is_object() {
                                continue;
                            }
                            let lrc_path = entry["lrcPath"]
                                .as_str()
                                .or_else(|| entry["path"].as_str())
                                .map(crate::identity::normalize_portable_library_path);
                            ins.execute(params![
                                tid,
                                lrc_path,
                                entry["offsetMs"].as_i64().unwrap_or(0),
                                entry["format"].as_str().unwrap_or("lrc"),
                                entry["inlineText"].as_str(),
                                entry["updatedAt"].as_i64().unwrap_or(now),
                            ])?;
                        }
                    }
                }
                _ => {}
            }

            write_watermark(
                tx,
                &wm_key,
                &WatermarkRecord {
                    watermark_revision: wm.watermark_revision + 1,
                    watermark_ms: now,
                    watermark_text: String::new(),
                    source_mtime_ms: mtime_ms,
                    source_size: size,
                },
                now,
            )?;
            Ok(())
        })?;
        report.json_domains_synced += 1;
    }

    Ok(())
}
