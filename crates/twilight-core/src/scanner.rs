//! Multi-threaded local music library scanner:
//! `walkdir` directory traversal -> incremental `(size, mtime_ms)` diff -> parallel `rayon`
//! `twilight-media` tag, ReplayGain, CUE, SACD ISO, and cover-cache extraction -> `twilight-db`
//! transactional batch commit + removal reconciliation + `%APPDATA%\TwilightEcho` legacy sync.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use rusqlite::params;
use sha2::{Digest, Sha256};
use tracing::{debug, warn};
use twilight_db::identity::{
    compute_stable_hex_id, normalize_portable_library_path, stable_cue_track_id,
};
use twilight_db::library::{
    CueSheetInput, PhysicalFileInput, TrackInput, remove_tracks, upsert_cue_sheets,
    upsert_physical_files, upsert_tracks,
};
use twilight_db::{LegacySyncReport, TwilightDb, sync_from_legacy_userdata};
use twilight_media::cue::{
    CueBaseTrackMetadata, ParsedCueSheet, decode_and_parse_cue, resolve_cue_audio_path,
    resolve_cue_tracks,
};
use twilight_media::tags::{AudioMetadata, ReplayGainTags, read_audio_metadata};
use walkdir::WalkDir;

use crate::error::CoreResult;

/// Audio file extensions indexed by the local library scanner (`src/shared/audioFormats.ts`).
pub const SUPPORTED_AUDIO_EXTENSIONS: [&str; 20] = [
    ".mp3", ".flac", ".wav", ".wave", ".aac", ".ogg", ".wma", ".m4a", ".mp4", ".aiff", ".aif",
    ".opus", ".webm", ".alac", ".ape", ".wv", ".dsf", ".dff", ".mqa", ".iso",
];

/// Returns `true` if `path` has a supported audio extension (case-insensitive).
pub fn is_supported_audio_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    let dotted = format!(".{}", ext.to_ascii_lowercase());
    SUPPORTED_AUDIO_EXTENSIONS.contains(&dotted.as_str())
}

/// Returns `true` if `path` is a `.cue` disc cue sheet.
pub fn is_cue_sheet_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
}

/// Scan scope / incremental policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScanMode {
    /// Skip files whose `(portable_path, size, mtime_ms)` matches `physical_files`.
    #[default]
    Incremental,
    /// Re-parse all discovered files regardless of unchanged size/mtime.
    Full,
}

/// Sub-track descriptor returned by an optional SACD `.iso` container metadata probe.
#[derive(Debug, Clone)]
pub struct SacdIsoSubTrack {
    /// 1-based SACD track index / identifier.
    pub track_number: u32,
    /// Disc number, if reported.
    pub disc_number: Option<u32>,
    /// Program source specifier (`"2ch:1"` or `"mch:1"` / URI sub-track key).
    pub sub_track: String,
    /// Native engine playable source URI (`"<iso>?area=2ch&track=1"`).
    pub source_uri: Option<String>,
    /// Track title.
    pub title: String,
    /// Performer / artist.
    pub artist: String,
    /// Album title.
    pub album: String,
    /// Album artist, if present.
    pub album_artist: Option<String>,
    /// Genre, if present.
    pub genre: Option<String>,
    /// Release year string.
    pub year: Option<String>,
    /// Track duration in seconds.
    pub duration_seconds: f64,
    /// DSD sample rate (Hz, e.g. `2_822_400`).
    pub sample_rate: Option<u32>,
    /// Bit depth (`1` for DSD).
    pub bit_depth: Option<u16>,
    /// Container/codec label (`"SACD ISO"` / `"DST"`).
    pub codec: String,
}

/// Callback trait allowing callers (e.g. `AppCore` holding a `tae::Engine`) to expand SACD `.iso`
/// programme tracks when encountered during scanning.
pub trait SacdIsoProbe: Send + Sync {
    /// Inspects `iso_path` and returns playable SACD programme tracks, if available.
    fn probe_iso(&self, iso_path: &Path) -> Vec<SacdIsoSubTrack>;
}

/// Default probe implementation backed by a live `tae::Engine`.
pub struct TaeSacdIsoProbe {
    engine: Arc<tae::Engine>,
}

impl TaeSacdIsoProbe {
    /// Creates an SACD ISO probe backed by `engine`.
    pub fn new(engine: Arc<tae::Engine>) -> Self {
        Self { engine }
    }
}

fn parse_u32_field(val: &serde_json::Value) -> Option<u32> {
    val.as_u64()
        .map(|n| n as u32)
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
}

fn non_empty_str(val: &serde_json::Value) -> Option<String> {
    val.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn sacd_area_from_source(source: &str) -> Option<&str> {
    let query = source.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "area"
            && !v.trim().is_empty()
        {
            return Some(v.trim());
        }
    }
    None
}

/// Parses `TAE_GetMetadata` JSON for an SACD `.iso` image, expanding all playable `isoTracks`
/// entries (`"<iso>?area=...&track=..."`) or falling back to top-level single-track metadata.
pub fn parse_sacd_iso_metadata_json(iso_path: &Path, raw_json: &str) -> Vec<SacdIsoSubTrack> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };
    let fallback_stem = iso_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("SACD Track")
        .to_string();

    if let Some(arr) = val.get("isoTracks").and_then(|v| v.as_array())
        && !arr.is_empty()
    {
        let mut out = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            let playable = item["playable"].as_bool().unwrap_or(true);
            let duration = item["duration"].as_f64().unwrap_or(0.0);
            if !playable || !duration.is_finite() || duration <= 0.0 {
                continue;
            }
            let tn = parse_u32_field(&item["trackNumber"])
                .unwrap_or((idx + 1) as u32)
                .max(1);
            let dn = parse_u32_field(&item["discNumber"]);
            let source_uri = non_empty_str(&item["source"])
                .unwrap_or_else(|| format!("{}?area=2ch&track={tn}", iso_path.to_string_lossy()));
            let area = sacd_area_from_source(&source_uri).unwrap_or("2ch");
            let sub_track = format!("{area}:{tn}");
            let codec = non_empty_str(&item["codec"]).unwrap_or_else(|| "SACD ISO".to_string());
            let title = non_empty_str(&item["title"]).unwrap_or_else(|| format!("Track {tn}"));
            let artist = non_empty_str(&item["artist"]).unwrap_or_default();
            let album = non_empty_str(&item["album"]).unwrap_or_else(|| fallback_stem.clone());
            let sr = item["sampleRate"]
                .as_u64()
                .filter(|&n| n > 0)
                .map(|n| n as u32);
            let bps = item["bitDepth"]
                .as_u64()
                .filter(|&n| n > 0)
                .map(|n| n as u16);

            out.push(SacdIsoSubTrack {
                track_number: tn,
                disc_number: dn,
                sub_track,
                source_uri: Some(source_uri),
                title,
                artist,
                album,
                album_artist: non_empty_str(&item["albumArtist"]),
                genre: non_empty_str(&item["genre"]),
                year: non_empty_str(&item["year"]),
                duration_seconds: duration,
                sample_rate: sr,
                bit_depth: bps,
                codec,
            });
        }
        return out;
    }

    let playable = val["playable"].as_bool().unwrap_or(false);
    let duration = val["duration"].as_f64().unwrap_or(0.0);
    if !playable || !duration.is_finite() || duration <= 0.0 {
        return Vec::new();
    }
    let tn = parse_u32_field(&val["trackNumber"]).unwrap_or(1).max(1);
    let dn = parse_u32_field(&val["discNumber"]);
    let source_uri = non_empty_str(&val["source"])
        .filter(|s| s.contains("?area="))
        .unwrap_or_else(|| format!("{}?area=2ch&track={tn}", iso_path.to_string_lossy()));
    let area = sacd_area_from_source(&source_uri).unwrap_or("2ch");
    let codec = non_empty_str(&val["codec"]).unwrap_or_else(|| "SACD ISO".to_string());

    vec![SacdIsoSubTrack {
        track_number: tn,
        disc_number: dn,
        sub_track: format!("{area}:{tn}"),
        source_uri: Some(source_uri),
        title: non_empty_str(&val["title"]).unwrap_or(fallback_stem),
        artist: non_empty_str(&val["artist"]).unwrap_or_default(),
        album: non_empty_str(&val["album"]).unwrap_or_default(),
        album_artist: non_empty_str(&val["albumArtist"]),
        genre: non_empty_str(&val["genre"]),
        year: non_empty_str(&val["year"]),
        duration_seconds: duration,
        sample_rate: val["sampleRate"]
            .as_u64()
            .filter(|&n| n > 0)
            .map(|n| n as u32),
        bit_depth: val["bitDepth"]
            .as_u64()
            .filter(|&n| n > 0)
            .map(|n| n as u16),
        codec,
    }]
}

impl SacdIsoProbe for TaeSacdIsoProbe {
    fn probe_iso(&self, iso_path: &Path) -> Vec<SacdIsoSubTrack> {
        let Ok(raw_json) = self.engine.metadata_json(&iso_path.to_string_lossy()) else {
            return Vec::new();
        };
        parse_sacd_iso_metadata_json(iso_path, &raw_json)
    }
}

/// Configuration for a [`LibraryScanner`] run.
#[derive(Clone)]
pub struct ScanOptions {
    /// Library roots to traverse.
    pub roots: Vec<PathBuf>,
    /// Incremental vs full re-parse mode.
    pub mode: ScanMode,
    /// Optional explicit directory for extracted cover thumbnails (`cover://<hash>.<ext>`).
    pub cover_cache_dir: Option<PathBuf>,
    /// Whether missing files inside scanned roots should be pruned from `tracks`/`physical_files`.
    pub reconcile_removals: bool,
    /// Optional path to `%APPDATA%\TwilightEcho` for incremental Electron legacy sync.
    pub legacy_userdata_dir: Option<PathBuf>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            mode: ScanMode::Incremental,
            cover_cache_dir: None,
            reconcile_removals: true,
            legacy_userdata_dir: None,
        }
    }
}

/// Metrics returned when a scan pass finishes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanSummary {
    /// Total audio files discovered on disk.
    pub discovered_files: usize,
    /// Audio files parsed cleanly.
    pub parsed_files: usize,
    /// Unchanged audio files skipped by incremental `(size, mtime_ms)` diff.
    pub skipped_unchanged: usize,
    /// Excluded files skipped due to `library_exclusions`.
    pub skipped_excluded: usize,
    /// External/sidecar `.cue` sheets parsed.
    pub cue_sheets_parsed: usize,
    /// Tracks inserted or updated in `twilight-db`.
    pub tracks_upserted: usize,
    /// Tracks pruned after disappearing from disk.
    pub tracks_removed: usize,
    /// Cover thumbnails written or reused in `cover_cache_dir`.
    pub covers_cached: usize,
    /// Per-file read/parse error messages encountered without aborting the scan.
    pub errors: Vec<String>,
    /// Optional legacy incremental sync report if `legacy_userdata_dir` was run.
    pub legacy_sync: Option<LegacySyncReport>,
}

/// High-throughput multi-threaded local library scanner & removal reconciler.
pub struct LibraryScanner {
    db: TwilightDb,
    sacd_probe: Option<Arc<dyn SacdIsoProbe>>,
}

impl LibraryScanner {
    /// Creates a scanner bound to `db`.
    pub fn new(db: TwilightDb) -> Self {
        Self {
            db,
            sacd_probe: None,
        }
    }

    /// Attaches an optional SACD `.iso` programme metadata probe.
    pub fn with_sacd_probe(mut self, probe: Arc<dyn SacdIsoProbe>) -> Self {
        self.sacd_probe = Some(probe);
        self
    }

    /// Scans `options.roots`, commits new/changed files, CUE sheets, and tracks in batches,
    /// reconciles deleted files, and optionally runs legacy Electron incremental sync.
    pub fn scan(&self, options: &ScanOptions) -> CoreResult<ScanSummary> {
        let mut summary = ScanSummary::default();

        if let Some(ref legacy_dir) = options.legacy_userdata_dir {
            let legacy_report = sync_from_legacy_userdata(&self.db, Some(legacy_dir.as_path()))?;
            summary.legacy_sync = Some(legacy_report);
        }

        if let Some(ref cover_dir) = options.cover_cache_dir {
            fs::create_dir_all(cover_dir)?;
        }

        let (exclusions, known_files, known_tracks_by_file) = self.load_known_state()?;

        let mut discovered_audio: Vec<DiscoveredFile> = Vec::new();
        let mut discovered_cues: Vec<DiscoveredFile> = Vec::new();
        let mut normalized_roots: Vec<String> = Vec::with_capacity(options.roots.len());

        for root in &options.roots {
            if !root.exists() {
                continue;
            }
            let norm_root = normalize_portable_library_path(&root.to_string_lossy());
            normalized_roots.push(norm_root);

            for entry in WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    let norm = normalize_portable_library_path(&e.path().to_string_lossy());
                    !is_path_excluded(&norm, &exclusions)
                })
            {
                let entry = match entry {
                    Ok(e) => e,
                    Err(err) => {
                        summary.errors.push(format!("walkdir error: {err}"));
                        continue;
                    }
                };
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let size = meta.len() as i64;
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let portable = normalize_portable_library_path(&path.to_string_lossy());

                if is_path_excluded(&portable, &exclusions) {
                    summary.skipped_excluded += 1;
                    continue;
                }

                if is_cue_sheet_path(path) {
                    discovered_cues.push(DiscoveredFile {
                        abs_path: path.to_path_buf(),
                        portable_path: portable,
                        size,
                        mtime_ms,
                    });
                } else if is_supported_audio_path(path) {
                    discovered_audio.push(DiscoveredFile {
                        abs_path: path.to_path_buf(),
                        portable_path: portable,
                        size,
                        mtime_ms,
                    });
                }
            }
        }

        summary.discovered_files = discovered_audio.len();

        // Determine which audio files actually need metadata extraction
        let mut to_parse: Vec<&DiscoveredFile> = Vec::new();
        let mut active_portable_paths: HashSet<String> = HashSet::new();
        for f in &discovered_audio {
            active_portable_paths.insert(f.portable_path.clone());
            let same_identity = known_files.get(&f.portable_path).is_some_and(|known| {
                known.size == f.size
                    && known.mtime_ms == f.mtime_ms
                    && known_tracks_by_file.contains_key(&known.file_key)
            });
            if options.mode == ScanMode::Full || !same_identity {
                to_parse.push(f);
            } else {
                summary.skipped_unchanged += 1;
            }
        }

        // Parse changed audio files in parallel with rayon
        let cover_dir = options.cover_cache_dir.clone();
        let parsed_results: Vec<ParsedAudioResult> = to_parse
            .par_iter()
            .map(|f| parse_single_audio_file(f, cover_dir.as_deref(), self.sacd_probe.as_deref()))
            .collect();

        let mut physical_batch: Vec<PhysicalFileInput> = Vec::with_capacity(parsed_results.len());
        let mut audio_tracks_by_portable: HashMap<String, ParsedAudioMetaSummary> = HashMap::new();
        let mut plain_tracks: Vec<TrackInput> = Vec::new();

        for res in parsed_results {
            match res {
                Ok(parsed) => {
                    summary.parsed_files += 1;
                    if parsed.cover_cached {
                        summary.covers_cached += 1;
                    }
                    physical_batch.push(parsed.physical);
                    audio_tracks_by_portable.insert(parsed.portable_path.clone(), parsed.summary);
                    plain_tracks.extend(parsed.tracks);
                }
                Err(msg) => {
                    warn!(error = %msg, "audio tag scan failed");
                    summary.errors.push(msg);
                }
            }
        }

        // Parse CUE sheets and partition matching backing files into virtual segment tracks
        let mut cue_sheets_batch: Vec<CueSheetInput> = Vec::new();
        let mut cue_tracks: Vec<TrackInput> = Vec::new();
        let mut cue_covered_audio_portables: HashSet<String> = HashSet::new();

        for cue_file in &discovered_cues {
            match parse_cue_into_tracks(
                cue_file,
                &audio_tracks_by_portable,
                &known_files,
                &mut summary,
            ) {
                Ok(Some((cue_input, segments, backing_portable))) => {
                    summary.cue_sheets_parsed += 1;
                    cue_sheets_batch.push(cue_input);
                    cue_tracks.extend(segments);
                    cue_covered_audio_portables.insert(backing_portable);
                }
                Ok(None) => {}
                Err(err) => summary.errors.push(err),
            }
        }

        // Filter out monolithic unsplit tracks if a CUE sheet partitioned them
        plain_tracks.retain(|t| {
            let norm = normalize_portable_library_path(&t.file_path);
            !cue_covered_audio_portables.contains(&norm) || t.cue_sheet_key.is_some()
        });

        let mut combined_tracks = plain_tracks;
        combined_tracks.extend(cue_tracks);

        // Also remove any previously indexed unsplit monolithic track covered by newly added CUEs
        let mut stale_track_ids: Vec<String> = Vec::new();
        if !cue_covered_audio_portables.is_empty() {
            for port in &cue_covered_audio_portables {
                if let Some(known) = known_files.get(port)
                    && let Some(tids) = known_tracks_by_file.get(&known.file_key)
                {
                    for (tid, has_cue) in tids {
                        if !has_cue {
                            stale_track_ids.push(tid.clone());
                        }
                    }
                }
            }
        }

        // Reconcile vanished files inside scanned roots
        if options.reconcile_removals && !normalized_roots.is_empty() {
            for (portable, known) in &known_files {
                let under_scanned_root = normalized_roots
                    .iter()
                    .any(|r| portable == r || portable.starts_with(&format!("{r}/")));
                if under_scanned_root
                    && (!active_portable_paths.contains(portable)
                        || is_path_excluded(portable, &exclusions))
                    && let Some(tids) = known_tracks_by_file.get(&known.file_key)
                {
                    for (tid, _) in tids {
                        stale_track_ids.push(tid.clone());
                    }
                }
            }
        }

        if !physical_batch.is_empty() {
            upsert_physical_files(&self.db, &physical_batch)?;
        }
        if !cue_sheets_batch.is_empty() {
            upsert_cue_sheets(&self.db, &cue_sheets_batch)?;
        }
        if !combined_tracks.is_empty() {
            for chunk in combined_tracks.chunks(2_000) {
                upsert_tracks(&self.db, chunk)?;
            }
            summary.tracks_upserted = combined_tracks.len();
        }
        if !stale_track_ids.is_empty() {
            stale_track_ids.sort();
            stale_track_ids.dedup();
            summary.tracks_removed = remove_tracks(&self.db, &stale_track_ids)?;
            self.record_removal_journal(&stale_track_ids)?;
        }

        debug!(
            discovered = summary.discovered_files,
            parsed = summary.parsed_files,
            skipped = summary.skipped_unchanged,
            cues = summary.cue_sheets_parsed,
            upserted = summary.tracks_upserted,
            removed = summary.tracks_removed,
            "local library scan completed"
        );

        Ok(summary)
    }

    fn load_known_state(
        &self,
    ) -> CoreResult<(
        Vec<String>,
        HashMap<String, KnownFileInfo>,
        HashMap<String, Vec<(String, bool)>>,
    )> {
        self.db
            .read(|conn| {
                let mut ex_stmt = conn.prepare_cached("SELECT path FROM library_exclusions")?;
                let exclusions: Vec<String> = ex_stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;

                let mut f_stmt = conn.prepare_cached(
                    "SELECT portable_path, file_key, size, mtime_ms FROM physical_files",
                )?;
                let mut files = HashMap::new();
                for row in f_stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })? {
                    let (port, key, size, mtime_ms) = row?;
                    files.insert(
                        port,
                        KnownFileInfo {
                            file_key: key,
                            size,
                            mtime_ms,
                        },
                    );
                }

                let mut t_stmt = conn.prepare_cached(
                    "SELECT file_key, id, cue_sheet_key IS NOT NULL FROM tracks WHERE source = 'local'",
                )?;
                let mut tracks_by_file: HashMap<String, Vec<(String, bool)>> = HashMap::new();
                for row in t_stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                })? {
                    let (fkey, tid, has_cue) = row?;
                    tracks_by_file.entry(fkey).or_default().push((tid, has_cue));
                }

                Ok((exclusions, files, tracks_by_file))
            })
            .map_err(Into::into)
    }

    fn record_removal_journal(&self, removed_track_ids: &[String]) -> CoreResult<()> {
        if removed_track_ids.is_empty() {
            return Ok(());
        }
        let now = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let payload = serde_json::json!({
            "removedTrackIds": removed_track_ids,
        })
        .to_string();
        self.db.write(|tx| {
            let next_rev: i64 = tx.query_row(
                "SELECT COALESCE(MAX(revision), 0) + 1 FROM library_history",
                [],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO library_history(revision, kind, payload_json, created_at) VALUES (?1, 'removal', ?2, ?3)",
                params![next_rev, payload, now],
            )?;
            Ok(())
        })?;
        Ok(())
    }
}

struct DiscoveredFile {
    abs_path: PathBuf,
    portable_path: String,
    size: i64,
    mtime_ms: i64,
}

#[derive(Clone)]
struct KnownFileInfo {
    file_key: String,
    size: i64,
    mtime_ms: i64,
}

#[derive(Clone)]
struct ParsedAudioMetaSummary {
    file_key: String,
    duration_seconds: f64,
    sample_rate: Option<i64>,
    bits_per_sample: Option<i64>,
    channels: Option<i64>,
    bitrate: Option<i64>,
    codec: String,
    is_lossless: bool,
    is_hi_res: bool,
    cover_ref: Option<String>,
    replay_gain: ReplayGainTags,
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    genre: String,
    release_date: Option<String>,
}

struct ParsedAudioSuccess {
    portable_path: String,
    physical: PhysicalFileInput,
    summary: ParsedAudioMetaSummary,
    tracks: Vec<TrackInput>,
    cover_cached: bool,
}

type ParsedAudioResult = Result<ParsedAudioSuccess, String>;

fn is_path_excluded(portable_path: &str, exclusions: &[String]) -> bool {
    let lower = portable_path.to_lowercase();
    exclusions.iter().any(|ex| {
        let ex_l = ex.to_lowercase();
        lower == ex_l || lower.starts_with(&format!("{ex_l}/"))
    })
}

fn parse_single_audio_file(
    file: &DiscoveredFile,
    cover_cache_dir: Option<&Path>,
    sacd_probe: Option<&dyn SacdIsoProbe>,
) -> ParsedAudioResult {
    let file_key = compute_stable_hex_id("file:", &file.portable_path);
    let abs_str = file.abs_path.to_string_lossy().into_owned();

    // Check SACD .iso container expansion first when a probe is available
    let is_iso = file
        .abs_path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("iso"));
    if is_iso && let Some(probe) = sacd_probe {
        let sub_tracks = probe.probe_iso(&file.abs_path);
        if !sub_tracks.is_empty() {
            let physical = PhysicalFileInput {
                file_key: file_key.clone(),
                root_id: None,
                abs_path: abs_str.clone(),
                size: file.size,
                mtime_ms: file.mtime_ms,
                ..Default::default()
            };
            let first = &sub_tracks[0];
            let tracks: Vec<TrackInput> = sub_tracks
                .iter()
                .map(|sub| TrackInput {
                    id: compute_stable_hex_id(
                        "local:sacd:",
                        &format!("{}:{}", file.portable_path, sub.sub_track),
                    ),
                    file_key: file_key.clone(),
                    source: "local".to_string(),
                    title: sub.title.clone(),
                    artist: sub.artist.clone(),
                    album: sub.album.clone(),
                    album_artist: sub.album_artist.clone().unwrap_or_default(),
                    genre: sub.genre.clone().unwrap_or_default(),
                    year: sub.year.as_deref().and_then(|y| y.parse::<i64>().ok()),
                    release_date: sub.year.clone(),
                    track_number: Some(i64::from(sub.track_number)),
                    disc_number: sub.disc_number.map(i64::from),
                    duration: sub.duration_seconds,
                    sample_rate: sub.sample_rate.map(i64::from),
                    bits_per_sample: sub.bit_depth.map(i64::from),
                    codec: sub.codec.clone(),
                    is_lossless: true,
                    is_hi_res: true,
                    sacd_iso_track: Some(i64::from(sub.track_number)),
                    file_path: abs_str.clone(),
                    source_payload_json: Some(
                        serde_json::json!({
                            "sacdSource": sub.source_uri,
                            "subTrack": sub.sub_track,
                        })
                        .to_string(),
                    ),
                    ..Default::default()
                })
                .collect();
            let summary = ParsedAudioMetaSummary {
                file_key,
                duration_seconds: first.duration_seconds,
                sample_rate: first.sample_rate.map(i64::from),
                bits_per_sample: first.bit_depth.map(i64::from),
                channels: Some(2),
                bitrate: None,
                codec: first.codec.clone(),
                is_lossless: true,
                is_hi_res: true,
                cover_ref: None,
                replay_gain: ReplayGainTags::default(),
                title: first.title.clone(),
                artist: first.artist.clone(),
                album: first.album.clone(),
                album_artist: first.album_artist.clone().unwrap_or_default(),
                genre: first.genre.clone().unwrap_or_default(),
                release_date: first.year.clone(),
            };
            return Ok(ParsedAudioSuccess {
                portable_path: file.portable_path.clone(),
                physical,
                summary,
                tracks,
                cover_cached: false,
            });
        }
    }

    let meta = read_audio_metadata(&file.abs_path, cover_cache_dir.is_some())
        .map_err(|e| format!("{}: {e}", file.abs_path.display()))?;

    let (cover_ref, cover_cached) =
        if let (Some(dir), Some(cover)) = (cover_cache_dir, meta.cover.as_ref()) {
            match store_cached_cover(dir, &cover.mime_type, &cover.data) {
                Ok(handle) => (Some(handle), true),
                Err(_) => (None, false),
            }
        } else {
            (None, false)
        };

    let codec = meta
        .format
        .clone()
        .or_else(|| {
            file.abs_path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_uppercase())
        })
        .unwrap_or_default();
    let sr = meta.sample_rate.map(i64::from);
    let bps = meta.bit_depth.map(i64::from);
    let is_lossless = matches!(
        codec.to_ascii_uppercase().as_str(),
        "FLAC" | "ALAC" | "WAV" | "AIFF" | "APE" | "WV" | "DSD" | "DSF" | "DFF" | "PCM" | "MQA"
    );
    let is_hi_res = is_lossless && (sr.unwrap_or(0) > 48_000 || bps.unwrap_or(16) >= 24);

    let rg_track = meta
        .replay_gain
        .replay_gain_track_gain_db
        .or(meta.replay_gain.r128_track_gain_db);
    let rg_album = meta
        .replay_gain
        .replay_gain_album_gain_db
        .or(meta.replay_gain.r128_album_gain_db);

    let physical = PhysicalFileInput {
        file_key: file_key.clone(),
        root_id: None,
        abs_path: abs_str.clone(),
        size: file.size,
        mtime_ms: file.mtime_ms,
        content_hash: None,
        replaygain_track_db: rg_track,
        replaygain_album_db: rg_album,
        lufs_integrated: None,
        true_peak_db: meta.replay_gain.replay_gain_track_peak,
        dynamic_range: None,
        missing_since: None,
    };

    let rg_json = serde_json::to_string(&meta.replay_gain).ok();
    let title = fallback_title(&meta, &file.abs_path);
    let source_track_id = meta.ncm_identity.as_ref().map(|n| n.music_id.to_string());

    // Handle embedded CUE sheet inside FLAC/APE containers if present
    let tracks = if let Some(ref embedded_cue) = meta.embedded_cue_sheet
        && let Ok(sheet) = twilight_media::cue::parse_cue_sheet(
            embedded_cue,
            twilight_media::cue::CueEncoding::Utf8,
        )
        && !sheet.tracks.is_empty()
    {
        let cue_key = compute_stable_hex_id("cue:emb:", &file.portable_path);
        build_cue_segment_tracks(
            &sheet,
            &file.abs_path,
            &file.abs_path,
            &cue_key,
            &file_key,
            meta.duration_seconds,
            sr,
            bps,
            meta.channels.map(i64::from),
            meta.bitrate.map(i64::from),
            &codec,
            is_lossless,
            is_hi_res,
            cover_ref.clone(),
            rg_json.clone(),
            &meta,
        )
    } else {
        vec![TrackInput {
            id: compute_stable_hex_id("local:", &file.portable_path),
            file_key: file_key.clone(),
            source: "local".to_string(),
            source_track_id,
            title: title.clone(),
            artist: meta.artist.clone(),
            album: meta.album.clone(),
            album_artist: meta.album_artist.clone().unwrap_or_default(),
            genre: meta.genre.clone().unwrap_or_default(),
            composer: meta.composer.clone().unwrap_or_default(),
            year: meta.year.map(i64::from),
            release_date: meta.release_date.clone(),
            track_number: meta.track_number.map(i64::from),
            disc_number: meta.disc_number.map(i64::from),
            duration: meta.duration_seconds,
            sample_rate: sr,
            bits_per_sample: bps,
            channels: meta.channels.map(i64::from),
            bitrate: meta.bitrate.map(i64::from),
            codec: codec.clone(),
            is_lossless,
            is_hi_res,
            file_path: abs_str,
            cover_ref: cover_ref.clone(),
            replaygain_json: rg_json,
            ..Default::default()
        }]
    };

    let summary = ParsedAudioMetaSummary {
        file_key,
        duration_seconds: meta.duration_seconds,
        sample_rate: sr,
        bits_per_sample: bps,
        channels: meta.channels.map(i64::from),
        bitrate: meta.bitrate.map(i64::from),
        codec,
        is_lossless,
        is_hi_res,
        cover_ref,
        replay_gain: meta.replay_gain,
        title,
        artist: meta.artist,
        album: meta.album,
        album_artist: meta.album_artist.unwrap_or_default(),
        genre: meta.genre.unwrap_or_default(),
        release_date: meta.release_date,
    };

    Ok(ParsedAudioSuccess {
        portable_path: file.portable_path.clone(),
        physical,
        summary,
        tracks,
        cover_cached,
    })
}

fn store_cached_cover(cache_dir: &Path, mime_type: &str, bytes: &[u8]) -> CoreResult<String> {
    if bytes.is_empty() {
        return Err(crate::error::CoreError::invalid_arg("empty cover data"));
    }
    let ext = if mime_type.contains("png") {
        "png"
    } else if mime_type.contains("webp") {
        "webp"
    } else if mime_type.contains("gif") {
        "gif"
    } else {
        "jpg"
    };
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(24);
    for byte in &digest[..12] {
        hex.push_str(&format!("{byte:02x}"));
    }
    let filename = format!("{hex}.{ext}");
    let out_path = cache_dir.join(&filename);
    if !out_path.exists() {
        fs::write(&out_path, bytes)?;
    }
    Ok(format!("cover://{filename}"))
}

fn fallback_title(meta: &AudioMetadata, path: &Path) -> String {
    if !meta.title.trim().is_empty() {
        return meta.title.trim().to_string();
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track")
        .to_string()
}

fn parse_cue_into_tracks(
    cue_file: &DiscoveredFile,
    parsed_audio: &HashMap<String, ParsedAudioMetaSummary>,
    known_files: &HashMap<String, KnownFileInfo>,
    _summary: &mut ScanSummary,
) -> Result<Option<(CueSheetInput, Vec<TrackInput>, String)>, String> {
    let bytes = fs::read(&cue_file.abs_path)
        .map_err(|e| format!("{}: {e}", cue_file.abs_path.display()))?;
    let sheet = decode_and_parse_cue(&bytes)
        .map_err(|e| format!("{}: {e}", cue_file.abs_path.display()))?;
    if sheet.file_refs.is_empty() || sheet.tracks.is_empty() {
        return Ok(None);
    }

    let cue_dir = cue_file.abs_path.parent().unwrap_or_else(|| Path::new(""));
    let audio_path =
        resolve_cue_audio_path(cue_dir, &sheet.file_refs[0], &SUPPORTED_AUDIO_EXTENSIONS)
            .map_err(|e| format!("{}: {e}", cue_file.abs_path.display()))?;
    if !audio_path.is_file() {
        return Ok(None);
    }

    let audio_portable = normalize_portable_library_path(&audio_path.to_string_lossy());
    let fresh_meta = parsed_audio.get(&audio_portable);
    let known_fkey = known_files.get(&audio_portable).map(|k| k.file_key.clone());
    let file_key = fresh_meta
        .map(|m| m.file_key.clone())
        .or(known_fkey)
        .unwrap_or_else(|| compute_stable_hex_id("file:", &audio_portable));

    let duration_sec = fresh_meta.map(|m| m.duration_seconds).unwrap_or(0.0);
    let base = CueBaseTrackMetadata {
        title: fresh_meta.map(|m| m.title.clone()),
        artist: fresh_meta.map(|m| m.artist.clone()),
        album: fresh_meta.map(|m| m.album.clone()),
        album_artist: fresh_meta.map(|m| m.album_artist.clone()),
        disc_subtitle: None,
        date: fresh_meta.and_then(|m| m.release_date.clone()),
        genre: fresh_meta.map(|m| m.genre.clone()),
        replay_gain: fresh_meta.map(|m| m.replay_gain).unwrap_or_default(),
    };

    let resolved = resolve_cue_tracks(&sheet, &cue_file.abs_path, &audio_path, duration_sec, &base);
    if resolved.is_empty() {
        return Ok(None);
    }

    let cue_key = compute_stable_hex_id("cue:", &cue_file.portable_path);
    let cue_hash_digest = Sha256::digest(&bytes);
    let cue_hash: String = cue_hash_digest[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let raw_meta_json = serde_json::json!({
        "title": sheet.title,
        "performer": sheet.performer,
        "date": sheet.date,
        "genre": sheet.genre,
        "discSubtitle": sheet.disc_subtitle,
    })
    .to_string();

    let cue_input = CueSheetInput {
        cue_key: cue_key.clone(),
        audio_file_key: Some(file_key.clone()),
        cue_path: cue_file.abs_path.to_string_lossy().into_owned(),
        cue_mtime_ms: cue_file.mtime_ms,
        cue_hash,
        encoding: format!("{:?}", sheet.encoding),
        raw_meta_json,
        track_count: resolved.len() as i64,
    };

    let segments: Vec<TrackInput> = resolved
        .into_iter()
        .map(|seg| {
            let audio_str = audio_path.to_string_lossy();
            let cue_str = cue_file.abs_path.to_string_lossy();
            let tid = stable_cue_track_id(&audio_str, &cue_str, seg.track_number);
            let rg_json = serde_json::to_string(&seg.replay_gain).ok();
            TrackInput {
                id: tid,
                file_key: file_key.clone(),
                source: "local".to_string(),
                title: seg.title,
                artist: seg.artist,
                album: seg.album,
                album_artist: seg.album_artist.unwrap_or_default(),
                genre: seg.genre.unwrap_or_default(),
                composer: seg.composer.unwrap_or_default(),
                year: seg
                    .date
                    .as_deref()
                    .and_then(|d| d.get(..4))
                    .and_then(|y| y.parse::<i64>().ok()),
                release_date: seg.date,
                track_number: Some(i64::from(seg.track_number)),
                disc_number: Some(1),
                duration: seg.duration_seconds,
                sample_rate: fresh_meta.and_then(|m| m.sample_rate),
                bits_per_sample: fresh_meta.and_then(|m| m.bits_per_sample),
                channels: fresh_meta.and_then(|m| m.channels),
                bitrate: fresh_meta.and_then(|m| m.bitrate),
                codec: fresh_meta.map(|m| m.codec.clone()).unwrap_or_default(),
                is_lossless: fresh_meta.is_some_and(|m| m.is_lossless),
                is_hi_res: fresh_meta.is_some_and(|m| m.is_hi_res),
                cue_sheet_key: Some(cue_key.clone()),
                cue_track_no: Some(i64::from(seg.track_number)),
                cue_start_sec: Some(seg.cue_range.start_seconds),
                cue_end_sec: seg.cue_range.end_seconds,
                file_path: audio_path.to_string_lossy().into_owned(),
                cover_ref: fresh_meta.and_then(|m| m.cover_ref.clone()),
                replaygain_json: rg_json,
                ..Default::default()
            }
        })
        .collect();

    Ok(Some((cue_input, segments, audio_portable)))
}

#[allow(clippy::too_many_arguments)]
fn build_cue_segment_tracks(
    sheet: &ParsedCueSheet,
    cue_or_container_path: &Path,
    audio_path: &Path,
    cue_key: &str,
    file_key: &str,
    duration_sec: f64,
    sr: Option<i64>,
    bps: Option<i64>,
    channels: Option<i64>,
    bitrate: Option<i64>,
    codec: &str,
    is_lossless: bool,
    is_hi_res: bool,
    cover_ref: Option<String>,
    rg_json: Option<String>,
    meta: &AudioMetadata,
) -> Vec<TrackInput> {
    let base = CueBaseTrackMetadata {
        title: (!meta.title.is_empty()).then_some(meta.title.clone()),
        artist: (!meta.artist.is_empty()).then_some(meta.artist.clone()),
        album: (!meta.album.is_empty()).then_some(meta.album.clone()),
        album_artist: meta.album_artist.clone(),
        disc_subtitle: meta.disc_subtitle.clone(),
        date: meta.release_date.clone(),
        genre: meta.genre.clone(),
        replay_gain: meta.replay_gain,
    };
    let resolved = resolve_cue_tracks(
        sheet,
        cue_or_container_path,
        audio_path,
        duration_sec,
        &base,
    );
    resolved
        .into_iter()
        .map(|seg| {
            let audio_str = audio_path.to_string_lossy();
            let container_str = cue_or_container_path.to_string_lossy();
            TrackInput {
                id: stable_cue_track_id(&audio_str, &container_str, seg.track_number),
                file_key: file_key.to_string(),
                source: "local".to_string(),
                title: seg.title,
                artist: seg.artist,
                album: seg.album,
                album_artist: seg.album_artist.unwrap_or_default(),
                genre: seg.genre.unwrap_or_default(),
                composer: seg.composer.unwrap_or_default(),
                year: seg
                    .date
                    .as_deref()
                    .and_then(|d| d.get(..4))
                    .and_then(|y| y.parse::<i64>().ok()),
                release_date: seg.date,
                track_number: Some(i64::from(seg.track_number)),
                disc_number: Some(1),
                duration: seg.duration_seconds,
                sample_rate: sr,
                bits_per_sample: bps,
                channels,
                bitrate,
                codec: codec.to_string(),
                is_lossless,
                is_hi_res,
                cue_sheet_key: Some(cue_key.to_string()),
                cue_track_no: Some(i64::from(seg.track_number)),
                cue_start_sec: Some(seg.cue_range.start_seconds),
                cue_end_sec: seg.cue_range.end_seconds,
                file_path: audio_path.to_string_lossy().into_owned(),
                cover_ref: cover_ref.clone(),
                replaygain_json: rg_json.clone(),
                ..Default::default()
            }
        })
        .collect()
}
