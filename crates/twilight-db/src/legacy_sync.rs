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
use crate::personal::{PreferenceState, build_target_key, normalize_music_tag_name};
use crate::pool::TwilightDb;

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
/// Legacy SQLite files are always opened with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` and
/// `PRAGMA query_only = ON`, and legacy JS UDFs are never invoked. Repeat runs skip unchanged
/// domains via `legacy_sync_watermarks`.
pub fn sync_from_legacy_userdata(
    db: &TwilightDb,
    legacy_root: Option<&Path>,
) -> DbResult<LegacySyncReport> {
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

    let lib_db_path = root.join("music-library.sqlite");
    if lib_db_path.is_file() {
        sync_music_library_sqlite(db, &lib_db_path, &mut report)?;
    }

    let core_db_path = root.join("core-state.sqlite");
    if core_db_path.is_file() {
        sync_core_state_sqlite(db, &core_db_path, &mut report)?;
    }

    sync_legacy_json_files(db, &root, &mut report)?;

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

fn sync_music_library_sqlite(
    db: &TwilightDb,
    path: &Path,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let legacy = open_legacy_sqlite_readonly(path)?;
    let (mtime_ms, size) = file_mtime_size(path);
    let now = now_epoch_ms();

    sync_legacy_library_core(&legacy, db, mtime_ms, size, now, report)?;
    sync_legacy_history(&legacy, db, now)?;
    sync_legacy_catalog(&legacy, db, now, report)?;
    sync_legacy_ratings_and_preferences(&legacy, db, now, report)?;
    sync_legacy_tags(&legacy, db, now, report)?;
    sync_legacy_focus(&legacy, db, now, report)?;
    sync_legacy_genres(&legacy, db, now, report)?;
    sync_legacy_queues(&legacy, db, now, report)?;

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
    let composite_fingerprint = format!("{legacy_lib_rev}:{max_seq}:{track_count}:{version_sum}");

    let wm = db.write(|tx| read_watermark(tx, "legacy_library"))?;
    if wm.watermark_text == composite_fingerprint
        && wm.source_mtime_ms == mtime_ms
        && wm.source_size == size
        && !composite_fingerprint.is_empty()
    {
        return Ok(());
    }

    // Load physical files
    let mut files = Vec::new();
    let mut file_paths_by_key: HashMap<String, String> = HashMap::new();
    if has_files {
        let mut stmt = legacy.prepare("SELECT file_key, file_path, audio_metadata FROM files")?;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })? {
            let (file_key, file_path, audio_meta_str) = row?;
            file_paths_by_key.insert(file_key.clone(), file_path.clone());
            let meta_val: Option<serde_json::Value> = audio_meta_str
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok());
            let fsize = meta_val
                .as_ref()
                .and_then(|v| v["size"].as_i64())
                .unwrap_or(0);
            let fmtime = meta_val
                .as_ref()
                .and_then(|v| v["mtimeMs"].as_i64())
                .unwrap_or(0);
            let hash = meta_val
                .as_ref()
                .and_then(|v| v["contentHash"].as_str().map(str::to_string));
            let rg_track = meta_val
                .as_ref()
                .and_then(|v| v["replayGainTrackDb"].as_f64());
            let rg_album = meta_val
                .as_ref()
                .and_then(|v| v["replayGainAlbumDb"].as_f64());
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
            let def: serde_json::Value = serde_json::from_str(&def_str).unwrap_or_default();
            let cue_path = def["cuePath"].as_str().unwrap_or(&cue_key).to_string();
            let track_count = def["tracks"]
                .as_array()
                .map(|a| a.len() as i64)
                .unwrap_or(0);
            cues.push(CueSheetInput {
                cue_key,
                audio_file_key: if audio_key.is_empty() {
                    None
                } else {
                    Some(audio_key)
                },
                cue_path,
                cue_mtime_ms: def["mtimeMs"].as_i64().unwrap_or(0),
                cue_hash: def["hash"].as_str().unwrap_or("").to_string(),
                encoding: def["encoding"].as_str().unwrap_or("utf-8").to_string(),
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
            let payload: serde_json::Value =
                serde_json::from_str(&payload_str).unwrap_or(serde_json::Value::Null);
            let file_path = payload["filePath"]
                .as_str()
                .map(str::to_string)
                .or_else(|| file_paths_by_key.get(&file_key).cloned())
                .unwrap_or_default();
            let mut wrapped_payload = payload.clone();
            if let Some(obj) = wrapped_payload.as_object_mut() {
                obj.insert("__legacySynced".to_string(), serde_json::json!(true));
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
            let codec = payload["codec"].as_str().unwrap_or("").to_string();
            let sr = payload["sampleRate"].as_i64();
            let bps = payload["bitsPerSample"].as_i64();
            let is_lossless = payload["isLossless"].as_bool().unwrap_or_else(|| {
                matches!(
                    codec.to_uppercase().as_str(),
                    "FLAC" | "ALAC" | "WAV" | "AIFF" | "APE" | "WV" | "DSD" | "DFF" | "DSF"
                )
            });
            let is_hi_res = payload["isHiRes"].as_bool().unwrap_or_else(|| {
                is_lossless && (sr.unwrap_or(0) > 48_000 || bps.unwrap_or(16) >= 24)
            });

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
                bits_per_sample: bps,
                channels: payload["channels"].as_i64(),
                bitrate: payload["bitrate"].as_i64(),
                codec,
                is_lossless,
                is_hi_res,
                cue_sheet_key: payload["cueSheetKey"].as_str().map(str::to_string),
                cue_track_no: payload["cueTrackNo"].as_i64(),
                cue_start_sec: payload["cueStart"].as_f64(),
                cue_end_sec: payload["cueEnd"].as_f64(),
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
                cue_meta_json: payload.get("cueMeta").map(|v| v.to_string()),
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
                     WHERE json_extract(p.target_key, '$[2]') = tracks.id
                        OR json_extract(p.target_key, '$[2]') = tracks.recording_key
                        OR json_extract(p.target_key, '$[2]') = tracks.logical_track_key
                     ORDER BY p.updated_at DESC LIMIT 1),
                    tracks.is_favorite
                 )",
                [],
            )?;
            tx.execute(
                "UPDATE tracks SET rating_steps = COALESCE(
                    (SELECT p.steps FROM personal_rating_values p
                     WHERE json_extract(p.target_key, '$[2]') = tracks.id
                        OR json_extract(p.target_key, '$[2]') = tracks.recording_key
                        OR json_extract(p.target_key, '$[2]') = tracks.logical_track_key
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
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "catalog_state")? || !table_exists(legacy, "catalog_entities")? {
        return Ok(());
    }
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
    if rev != 0 && rev == wm.watermark_revision && entity_count == wm.watermark_ms {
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
                _ => {
                    rec_ins.execute(params![id, title, artist, meta, now])?;
                }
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
        if rev == 0 || rev != wm.watermark_revision || ratings.len() as i64 != wm.watermark_ms {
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
                for (tkey, _kind, steps, rrev, uat) in &ratings {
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
                write_watermark(
                    tx,
                    "legacy_ratings",
                    &WatermarkRecord {
                        watermark_revision: rev,
                        watermark_ms: ratings.len() as i64,
                        watermark_text: String::new(),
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
        if rev == 0 || rev != wm.watermark_revision || prefs.len() as i64 != wm.watermark_ms {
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
                for (tkey, _kind, state_str, prev, uat) in &prefs {
                    let st = PreferenceState::parse(state_str);
                    ins.execute(params![tkey, st.as_str(), uat, prev])?;
                    if let Ok(arr) = serde_json::from_str::<Vec<String>>(tkey)
                        && let Some(entity_id) = arr.get(2)
                    {
                        mirror.execute(params![tkey, entity_id])?;
                    }
                    count += 1;
                }
                drop(ins);
                drop(mirror);

                write_watermark(
                    tx,
                    "legacy_preferences",
                    &WatermarkRecord {
                        watermark_revision: rev,
                        watermark_ms: prefs.len() as i64,
                        watermark_text: String::new(),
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

    // Check `personal_preference_playlists` independently of `personal_preferences_state.revision`.
    if table_exists(legacy, "personal_preference_playlists")? {
        let env: Option<(i64, String, String)> = legacy
            .query_row(
                "SELECT revision, payload, default_id FROM personal_preference_playlists WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((pl_rev, payload_str, default_id)) = env {
            let wm = db.write(|tx| read_watermark(tx, "legacy_preference_playlists"))?;
            let payload_len = payload_str.len() as i64;
            if pl_rev == 0 || pl_rev != wm.watermark_revision || payload_len != wm.watermark_ms {
                let pl_synced = db.write(|tx| {
                    let count = if let Ok(list) =
                        serde_json::from_str::<Vec<serde_json::Value>>(&payload_str)
                    {
                        upsert_legacy_playlists_slice_tx(tx, &list, Some(&default_id), pl_rev, now)?
                    } else {
                        0
                    };
                    write_watermark(
                        tx,
                        "legacy_preference_playlists",
                        &WatermarkRecord {
                            watermark_revision: pl_rev,
                            watermark_ms: payload_len,
                            watermark_text: String::new(),
                            source_mtime_ms: 0,
                            source_size: 0,
                        },
                        now,
                    )?;
                    Ok(count)
                })?;
                report.playlists_synced += pl_synced;
            }
        }
    }
    Ok(())
}

fn upsert_legacy_playlists_slice_tx(
    tx: &Transaction<'_>,
    list: &[serde_json::Value],
    default_fav_id: Option<&str>,
    envelope_rev: i64,
    now: i64,
) -> DbResult<usize> {
    let mut synced = 0usize;
    for pl in list {
        let Some(id) = pl["id"].as_str() else {
            continue;
        };
        let name = pl["name"].as_str().unwrap_or("Playlist");
        let is_fav = default_fav_id == Some(id) || pl["isDefault"].as_bool().unwrap_or(false);
        let kind = if is_fav {
            "favorites"
        } else if pl.get("aggregateRule").is_some_and(|v| !v.is_null()) {
            "aggregate"
        } else {
            "manual"
        };
        let desc = pl["description"].as_str().unwrap_or("");
        let cover = pl["cover"].as_str();
        let agg = pl
            .get("aggregateRule")
            .filter(|v| !v.is_null())
            .map(|v| v.to_string());
        let ext = pl["externalSourcePath"].as_str();
        let updated = pl["updatedAt"].as_i64().unwrap_or(now);

        let existing_rev: Option<i64> = tx
            .query_row(
                "SELECT revision FROM playlists WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if existing_rev.is_some_and(|r| r > envelope_rev && envelope_rev > 0) {
            continue;
        }

        tx.execute(
            "INSERT INTO playlists(id, name, kind, description, cover_ref, is_favorites_backing, aggregate_rule_json, external_source_path, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                kind = excluded.kind,
                description = excluded.description,
                cover_ref = COALESCE(excluded.cover_ref, playlists.cover_ref),
                is_favorites_backing = excluded.is_favorites_backing,
                aggregate_rule_json = excluded.aggregate_rule_json,
                external_source_path = excluded.external_source_path,
                revision = MAX(playlists.revision, excluded.revision),
                updated_at = excluded.updated_at",
            params![
                id,
                name,
                kind,
                desc,
                cover,
                i64::from(is_fav),
                agg,
                ext,
                envelope_rev.max(1),
                updated,
            ],
        )?;
        tx.execute(
            "DELETE FROM playlist_items WHERE playlist_id = ?1",
            params![id],
        )?;

        if let Some(tracks_arr) = pl["tracks"].as_array() {
            let mut ins = tx.prepare_cached(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (pos, tr) in tracks_arr.iter().enumerate() {
                let tid = tr["id"]
                    .as_str()
                    .or_else(|| tr.as_str())
                    .unwrap_or_default();
                if tid.is_empty() {
                    continue;
                }
                let src = tr["source"].as_str().unwrap_or("local");
                let fp = tr["filePath"].as_str().unwrap_or("");
                let portable = crate::identity::normalize_portable_library_path(fp);
                let rev_path = crate::identity::reverse_playlist_path(&portable);
                let eid = tr["entryId"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{id}:{pos}:{tid}"));
                let snap = if tr.is_object() {
                    Some(tr.to_string())
                } else {
                    None
                };
                ins.execute(params![
                    id, pos as i64, eid, tid, src, portable, rev_path, snap, updated,
                ])?;
            }
        }
        synced += 1;
    }
    Ok(synced)
}

fn sync_legacy_tags(
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "personal_tags")? {
        return Ok(());
    }
    let rev: i64 = if table_exists(legacy, "personal_tags_state")? {
        legacy
            .query_row(
                "SELECT revision + link_revision FROM personal_tags_state WHERE profile_id = 'default'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0)
    } else {
        0
    };
    let wm = db.write(|tx| read_watermark(tx, "legacy_tags"))?;
    let mut tags = Vec::new();
    let mut tstmt = legacy.prepare(
        "SELECT id, name, normalized_name, updated_at FROM personal_tags WHERE profile_id = 'default'",
    )?;
    for row in tstmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })? {
        tags.push(row?);
    }
    let mut members = Vec::new();
    if table_exists(legacy, "personal_tag_members")? {
        let mut mstmt = legacy.prepare(
            "SELECT tag_id, entity_id FROM personal_tag_members WHERE profile_id = 'default'",
        )?;
        for row in mstmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            members.push(row?);
        }
    }
    let total = tags.len() + members.len();
    if rev != 0 && rev == wm.watermark_revision && total as i64 == wm.watermark_ms {
        return Ok(());
    }

    db.write(|tx| {
        let mut ins_tag = tx.prepare_cached(
            "INSERT INTO personal_tags(id, normalized_name, display_name, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(id) DO UPDATE SET
                normalized_name = excluded.normalized_name,
                display_name = excluded.display_name,
                updated_at = MAX(personal_tags.updated_at, excluded.updated_at)",
        )?;
        for (id, name, norm, uat) in &tags {
            let n = if norm.is_empty() {
                normalize_music_tag_name(name)
            } else {
                norm.clone()
            };
            ins_tag.execute(params![id, n, name, uat])?;
        }
        drop(ins_tag);

        let mut ins_mem = tx.prepare_cached(
            "INSERT OR IGNORE INTO personal_tag_assignments(tag_id, target_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?3)",
        )?;
        for (tag_id, entity_id) in &members {
            let tkey = build_target_key("entity", "recording", entity_id);
            ins_mem.execute(params![tag_id, tkey, now])?;
        }
        drop(ins_mem);

        write_watermark(
            tx,
            "legacy_tags",
            &WatermarkRecord {
                watermark_revision: rev,
                watermark_ms: total as i64,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )?;
        Ok(())
    })?;

    report.tags_synced += total;
    Ok(())
}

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

fn sync_legacy_genres(
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "music_genres")? {
        return Ok(());
    }
    let rev: i64 = if table_exists(legacy, "music_genre_state")? {
        legacy
            .query_row(
                "SELECT value FROM music_genre_state WHERE key = 'revision'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0)
    } else {
        0
    };
    let mut nodes = Vec::new();
    let mut stmt = legacy.prepare("SELECT id, name, name_en, parent_id FROM music_genres")?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })? {
        nodes.push(row?);
    }
    let wm = db.write(|tx| read_watermark(tx, "legacy_genres"))?;
    if rev != 0 && rev == wm.watermark_revision && nodes.len() as i64 == wm.watermark_ms {
        return Ok(());
    }

    db.write(|tx| {
        let mut ins = tx.prepare_cached(
            "INSERT INTO music_genres(id, slug, name, is_builtin, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?5)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at",
        )?;
        for (id, name, name_en, _) in &nodes {
            let slug = format!("{}:{}", id.to_lowercase(), name_en.to_lowercase());
            ins.execute(params![id, slug, name, name_en, now])?;
        }
        drop(ins);

        let mut edge_ins = tx.prepare_cached(
            "INSERT OR IGNORE INTO music_genre_edges(parent_genre_id, child_genre_id) VALUES (?1, ?2)",
        )?;
        for (id, _, _, parent_opt) in &nodes {
            if let Some(pid) = parent_opt.as_deref().filter(|p| !p.is_empty() && *p != id.as_str()) {
                edge_ins.execute(params![pid, id])?;
            }
        }
        drop(edge_ins);

        write_watermark(
            tx,
            "legacy_genres",
            &WatermarkRecord {
                watermark_revision: rev,
                watermark_ms: nodes.len() as i64,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )?;
        Ok(())
    })?;

    report.genres_synced += nodes.len();
    Ok(())
}

fn sync_legacy_queues(
    legacy: &Connection,
    db: &TwilightDb,
    now: i64,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    if !table_exists(legacy, "queues")? || !table_exists(legacy, "queue_entries")? {
        return Ok(());
    }
    let mut queues = Vec::new();
    let mut qstmt = legacy.prepare(
        "SELECT id, revision, created_at, selected_entry, ordering, total_count, state, play_mode
         FROM queues WHERE state = 'ready'",
    )?;
    for row in qstmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    })? {
        queues.push(row?);
    }

    let wm = db.write(|tx| read_watermark(tx, "legacy_queues"))?;
    let rev_sum: i64 = queues.iter().map(|q| q.1 + 1).sum();
    if !queues.is_empty()
        && rev_sum == wm.watermark_revision
        && queues.len() as i64 == wm.watermark_ms
    {
        return Ok(());
    }

    let mut estmt = legacy.prepare(
        "SELECT position, entry_id, track_id, original_position FROM queue_entries WHERE queue_id = ?1 ORDER BY position ASC",
    )?;
    let has_snaps = table_exists(legacy, "queue_snapshots")?;

    let mut synced = 0usize;
    for (qid, qrev, created_at, selected, ordering, total, state, play_mode) in &queues {
        let mapped_mode = play_mode.as_deref().map(|m| match m {
            "listLoop" => "loop",
            "repeat" => "repeat_one",
            "shuffle" => "shuffle",
            _ => "sequential",
        });
        let entries: Vec<(i64, String, String, i64)> = estmt
            .query_map(params![qid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut snaps = Vec::new();
        if has_snaps {
            let mut sstmt = legacy.prepare_cached(
                "SELECT entry_id, payload FROM queue_snapshots WHERE queue_id = ?1",
            )?;
            for row in sstmt.query_map(params![qid], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                snaps.push(row?);
            }
        }

        db.write(|tx| {
            let local_rev: Option<i64> = tx
                .query_row("SELECT revision FROM queues WHERE id = ?1", params![qid], |r| r.get(0))
                .optional()?;
            if local_rev.is_some_and(|r| r >= *qrev && *qrev > 0) {
                return Ok(());
            }
            tx.execute("DELETE FROM queues WHERE id = ?1", params![qid])?;
            tx.execute(
                "INSERT INTO queues(id, state, ordering, play_mode, selected_entry, total_count, revision, source_kind, source_meta_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'legacy', '{}', ?8, ?9)",
                params![
                    qid,
                    state,
                    ordering,
                    mapped_mode,
                    selected,
                    total,
                    (*qrev).max(1),
                    created_at,
                    now,
                ],
            )?;
            let mut ins_e = tx.prepare_cached(
                "INSERT INTO queue_entries(queue_id, position, original_position, entry_id, track_id)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (pos, eid, tid, orig) in &entries {
                ins_e.execute(params![qid, pos, orig, eid, tid])?;
            }
            drop(ins_e);
            let mut ins_s = tx.prepare_cached(
                "INSERT OR IGNORE INTO queue_snapshots(queue_id, entry_id, payload_json) VALUES (?1, ?2, ?3)",
            )?;
            for (eid, payload) in &snaps {
                ins_s.execute(params![qid, eid, payload])?;
            }
            Ok(())
        })?;
        synced += 1;
    }

    db.write(|tx| {
        write_watermark(
            tx,
            "legacy_queues",
            &WatermarkRecord {
                watermark_revision: rev_sum,
                watermark_ms: queues.len() as i64,
                watermark_text: String::new(),
                source_mtime_ms: 0,
                source_size: 0,
            },
            now,
        )
    })?;
    report.queues_synced += synced;
    Ok(())
}

fn sync_core_state_sqlite(
    db: &TwilightDb,
    path: &Path,
    report: &mut LegacySyncReport,
) -> DbResult<()> {
    let core = open_legacy_sqlite_readonly(path)?;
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

    // Remaining core-state domains (`versions`, `inbox`, `podcast-preferences`, `eq-preferences`)
    for domain in ["versions", "inbox", "podcast-preferences", "eq-preferences"] {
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
                "legacy_playlists_json" => {
                    let arr = parsed
                        .get("data")
                        .and_then(|d| d.as_array())
                        .or_else(|| parsed.as_array());
                    if let Some(list) = arr {
                        let count = upsert_legacy_playlists_slice_tx(tx, list, None, 1, now)?;
                        report.playlists_synced += count;
                    }
                }
                "playback_bookmarks" => {
                    if let Some(arr) = parsed.as_array().or_else(|| parsed["bookmarks"].as_array())
                    {
                        let mut ins = tx.prepare_cached(
                            "INSERT INTO bookmarks(id, track_id, title, position_sec, note, created_at, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                             ON CONFLICT(id) DO UPDATE SET
                                title = excluded.title,
                                position_sec = excluded.position_sec,
                                note = excluded.note,
                                updated_at = MAX(bookmarks.updated_at, excluded.updated_at)",
                        )?;
                        for b in arr {
                            let Some(id) = b["id"].as_str() else { continue };
                            let Some(tid) = b["trackId"].as_str() else { continue };
                            ins.execute(params![
                                id,
                                tid,
                                b["title"].as_str().unwrap_or(""),
                                b["position"].as_f64().or_else(|| b["positionSec"].as_f64()).unwrap_or(0.0),
                                b["note"].as_str().unwrap_or(""),
                                b["updatedAt"].as_i64().unwrap_or(now),
                            ])?;
                        }
                    }
                }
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
