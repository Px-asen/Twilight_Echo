//! Multi-threaded local music library scanner:
//! `walkdir` directory traversal -> incremental `(size, mtime_ms)` diff -> parallel `rayon`
//! `twilight-media` tag, ReplayGain, CUE, SACD ISO, and cover-cache extraction -> `twilight-db`
//! transactional batch commit + removal reconciliation + `%APPDATA%\TwilightEcho` legacy sync.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use parking_lot::Mutex;
use rayon::prelude::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{debug, warn};
use twilight_db::identity::{
    compute_stable_hex_id, is_drive_prefix, normalize_portable_library_path,
    portable_library_root, stable_cue_track_id,
};
use twilight_db::library::{
    CueSheetInput, PhysicalFileInput, TrackInput, commit_scanned_library_replacing, remove_tracks,
};
use twilight_db::music_preferences::exclusions::{
    RemoveTracksResult, clear_exclusions, remove_exclusion, remove_tracks_from_library,
};
use twilight_db::{LegacySyncReport, TwilightDb, sync_from_legacy_userdata};
use twilight_media::cue::{
    CueBaseTrackMetadata, ParsedCueSheet, decode_and_parse_cue, resolve_cue_audio_path,
    resolve_cue_tracks,
};
use twilight_media::tags::{
    AudioMetadata, ReplayGainTags, TrackIdentityScope, TrackIdentityTags, read_audio_metadata,
};
use walkdir::WalkDir;
use crate::hub::decoder::PluginDecoderHost;

use crate::error::{CoreError, CoreResult};
use crate::i18n::{AppLocale, pick};
use crate::settings::SettingsStore;
use crate::watcher::{LibraryWatchChange, LibraryWatcherService};

mod watch_paths;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScanMode {
    /// Skip unchanged files, except when their saved metadata needs repair.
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
    /// True when cancelled at a checkpoint. Already committed batches remain available.
    pub cancelled: bool,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanPhase {
    #[default]
    Discovering,
    Parsing,
    Writing,
    Reconciling,
}

/// Confirmed work only. Persisted counts advance after each successful database transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub phase: ScanPhase,
    pub total_files: usize,
    pub checked_files: usize,
    /// Parsing attempts in the current pass, including failures. This is live work,
    /// separate from the source contract's committed `parsed_files` counter.
    #[serde(default)]
    pub metadata_attempts: usize,
    /// Metadata attempts acknowledged after the database commit, including failures.
    pub parsed_files: usize,
    pub persisted_tracks: usize,
    pub failed_files: usize,
    pub current_path: String,
}

pub trait ScanObserver: Send + Sync {
    /// Returns false to cancel; may wait until a paused job is resumed.
    fn checkpoint(&self) -> bool;
    fn progress(&self, progress: ScanProgress);
}

struct UncontrolledScan;
impl ScanObserver for UncontrolledScan {
    fn checkpoint(&self) -> bool {
        true
    }
    fn progress(&self, _: ScanProgress) {}
}

/// High-throughput multi-threaded local library scanner & removal reconciler.
pub struct LibraryScanner {
    db: TwilightDb,
    sacd_probe: std::sync::OnceLock<Arc<dyn SacdIsoProbe>>,
    settings: std::sync::OnceLock<std::sync::Weak<SettingsStore>>,
    decoder_host: std::sync::OnceLock<Arc<PluginDecoderHost>>,
    scan_lock: Mutex<()>,
    pub(crate) catalog_index: crate::catalog_index::CatalogIndex,
}

impl LibraryScanner {
    /// Creates a scanner bound to `db`.
    pub fn new(db: TwilightDb) -> Self {
        Self {
            db,
            sacd_probe: std::sync::OnceLock::new(),
            settings: std::sync::OnceLock::new(),
            decoder_host: Default::default(),
            scan_lock: Mutex::new(()),
            catalog_index: Default::default(),
        }
    }

    pub(crate) fn attach_settings(&self, settings: &Arc<SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
    }

    pub(crate) fn attach_decoder_host(&self, host: Arc<PluginDecoderHost>) {
        let _ = self.decoder_host.set(host);
    }

    pub fn is_supported_audio_path(&self, path: &Path) -> bool {
        is_supported_audio_path(path) || self.decoder_host.get().is_some_and(|h| h.supports(path))
    }

    fn resolved_locale(&self) -> AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(AppLocale::ZhCn)
    }

    /// Returns a handle to the underlying SQLite database.
    pub fn db(&self) -> &TwilightDb {
        &self.db
    }

    /// Attaches an optional SACD `.iso` programme metadata probe.
    pub(crate) fn attach_sacd_probe(&self, probe: Arc<dyn SacdIsoProbe>) {
        let _ = self.sacd_probe.set(probe);
    }

    pub fn with_sacd_probe(self, probe: Arc<dyn SacdIsoProbe>) -> Self {
        let _ = self.sacd_probe.set(probe);
        self
    }

    /// Scans `options.roots`, commits new/changed files, CUE sheets, and tracks in batches,
    /// reconciles deleted files, and optionally runs legacy Electron incremental sync.
    pub fn scan(&self, options: &ScanOptions) -> CoreResult<ScanSummary> {
        self.scan_observed(options, &UncontrolledScan)
    }

    pub(crate) fn maintain_files(&self, work: impl FnOnce()) {
        let _scan = self.scan_lock.lock();
        work();
    }

    pub fn reset_epoch(&self) -> CoreResult<i64> {
        Ok(twilight_db::library::library_reset_epoch(&self.db)?)
    }

    /// Shares the scanner's write lane, so no in-flight metadata reply can
    /// reinsert tracks after the reset transaction completes.
    pub fn reset_library(
        &self,
        revision: i64,
    ) -> CoreResult<twilight_db::library::LibraryResetResult> {
        let _scan_guard = self.scan_lock.lock();
        Ok(twilight_db::library::reset_local_library(
            &self.db, revision,
        )?)
    }

    pub fn scan_observed(
        &self,
        options: &ScanOptions,
        observer: &dyn ScanObserver,
    ) -> CoreResult<ScanSummary> {
        self.scan_pass(options, None, observer)
    }

    pub(crate) fn scan_watched(
        &self,
        options: &ScanOptions,
        changes: &[LibraryWatchChange],
        observer: &dyn ScanObserver,
    ) -> CoreResult<ScanSummary> {
        self.scan_pass(options, Some(changes), observer)
    }

    fn scan_pass(
        &self,
        options: &ScanOptions,
        changes: Option<&[LibraryWatchChange]>,
        observer: &dyn ScanObserver,
    ) -> CoreResult<ScanSummary> {
        let locale = self.resolved_locale();
        let epoch = self.reset_epoch()?;
        let _scan_guard = self.scan_lock.lock();
        if self.reset_epoch()? != epoch {
            return Err(crate::CoreError::Conflict(
                pick(locale, "媒体库已重置，请重新发起扫描", "Library was reset; please start a new scan").into(),
            ));
        }
        let mut summary = ScanSummary::default();
        let mut progress = ScanProgress::default();
        macro_rules! checkpoint {
            () => {
                if !observer.checkpoint() {
                    summary.cancelled = true;
                    return Ok(summary);
                }
            };
        }
        checkpoint!();

        if let Some(ref legacy_dir) = options.legacy_userdata_dir {
            let legacy_report = self.catalog_index.after_import(&self.db, || {
                sync_from_legacy_userdata(&self.db, Some(legacy_dir.as_path()))
            })?;
            summary.legacy_sync = Some(legacy_report);
        }

        if let Some(ref cover_dir) = options.cover_cache_dir {
            fs::create_dir_all(cover_dir)?;
        }

        let mut watched = None;
        if let Some(changes) = changes {
            watched = watch_paths::discover(self, changes, observer);
            checkpoint!();
        }
        let scoped = match &watched {
            Some(input) => self.db.read(|conn| KnownState::read_watched(conn, input))?,
            None => None,
        };
        let known = match scoped {
            Some(known) => known,
            None => {
                watched = None;
                self.load_known_state()?
            }
        };
        let exclusions = &known.exclusions;

        let (watched_paths, mut discovered_audio) = match watched {
            Some(input) => (Some(input.paths), input.audio),
            None => (None, Vec::new()),
        };
        let mut discovered_cues: Vec<DiscoveredFile> = Vec::new();
        let mut normalized_roots: Vec<String> = Vec::with_capacity(options.roots.len());
        let mut readable_roots = 0;

        for root in options.roots.iter().filter(|_| watched_paths.is_none()) {
            checkpoint!();
            // An interrupted job saved by 1.0.0 can still name a whole drive as `e:`.
            let root = &match root.to_str() {
                Some(raw) if is_drive_prefix(raw) => PathBuf::from(portable_library_root(raw)),
                _ => root.clone(),
            };
            if !root.is_dir() {
                summary
                    .errors
                    .push(match locale {
                        AppLocale::ZhCn => format!("无法读取音乐文件夹：{}", root.display()),
                        AppLocale::EnUs => format!("Cannot read music folder: {}", root.display()),
                    });
                continue;
            }
            let norm_root = scan_path(&root.to_string_lossy());
            let mut root_complete = true;
            readable_roots += 1;

            for entry in WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    if !e.file_type().is_dir() {
                        return true;
                    }
                    let norm = normalize_portable_library_path(&e.path().to_string_lossy());
                    !is_path_excluded(&norm, exclusions)
                })
            {
                checkpoint!();
                let entry = match entry {
                    Ok(e) => e,
                    Err(err) => {
                        summary.errors.push(format!("walkdir error: {err}"));
                        root_complete = false;
                        continue;
                    }
                };
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let is_cue = is_cue_sheet_path(path);
                let is_audio = !is_cue && self.is_supported_audio_path(path);
                if !is_cue && !is_audio && exclusions.is_empty() {
                    continue;
                }
                let portable = scan_path(&path.to_string_lossy());
                if is_path_excluded(&portable, exclusions) {
                    summary.skipped_excluded += 1;
                    continue;
                }
                if !is_cue && !is_audio {
                    continue;
                }
                let meta = match entry.metadata() {
                    Ok(meta) => meta,
                    Err(error) => {
                        root_complete = false;
                        summary.errors.push(format!("{}: {error}", path.display()));
                        continue;
                    }
                };
                let file = DiscoveredFile::new(path.to_path_buf(), portable, &meta);
                if is_cue {
                    discovered_cues.push(file);
                } else {
                    discovered_audio.push(file);
                    progress.total_files = discovered_audio.len();
                    progress.current_path = path.to_string_lossy().into_owned();
                    observer.progress(progress.clone());
                }
            }
            // An inaccessible subtree is not evidence that its tracks were deleted.
            if root_complete {
                normalized_roots.push(norm_root);
            }
        }

        // Overlapping watch roots describe the same input. Keep one extraction/write per file.
        discovered_audio.sort_unstable_by(|a, b| a.portable_path.cmp(&b.portable_path));
        discovered_audio.dedup_by(|a, b| a.portable_path == b.portable_path);
        discovered_cues.sort_unstable_by(|a, b| a.portable_path.cmp(&b.portable_path));
        discovered_cues.dedup_by(|a, b| a.portable_path == b.portable_path);
        summary.discovered_files = discovered_audio.len();
        progress.total_files = discovered_audio.len();
        if watched_paths.is_none() && !options.roots.is_empty() && readable_roots == 0 {
            return Err(crate::error::CoreError::NotFound(summary.errors.join("；")));
        }

        let active: HashSet<_> = discovered_audio
            .iter()
            .map(|f| f.portable_path.as_str())
            .collect();
        let mut sidecars: HashMap<String, Vec<PreparedCue>> = HashMap::new();
        let mut invalid_sheets = HashSet::new();
        let mut targets_by_sheet = HashMap::new();
        let extra = self.decoder_host.get().map(|host| host.extensions()).unwrap_or_default();
        let extensions: Vec<_> = SUPPORTED_AUDIO_EXTENSIONS.into_iter().chain(extra.iter().map(String::as_str)).collect();
        for cue in &discovered_cues {
            checkpoint!();
            match prepare_cue(cue, &extensions) {
                Ok(None) => continue,
                Ok(Some(prepared)) => {
                    targets_by_sheet.insert(prepared.path.clone(), prepared.backing.clone());
                    if !active.contains(prepared.backing.as_str()) {
                        continue;
                    }
                    sidecars
                        .entry(prepared.backing.clone())
                        .or_default()
                        .push(prepared);
                }
                Err(err) => {
                    invalid_sheets.insert(cue.portable_path.clone());
                    progress.failed_files += 1;
                    summary.errors.push(err);
                }
            }
        }

        let under_scanned_root = |p: &str| {
            normalized_roots.iter().any(|r| {
                p.strip_prefix(r.as_str()).is_some_and(|rest| {
                    // 1.0.0 indexed a whole drive as `e:music/a.flac`. Those rows are stale copies.
                    rest.is_empty() || rest.starts_with('/') || is_drive_prefix(r)
                })
            })
        };
        let mut to_parse = Vec::new();
        let mut readable_inputs = HashSet::new();
        let mut moved_sheets: HashMap<&str, HashSet<&str>> = HashMap::new();
        for f in &discovered_audio {
            checkpoint!();
            let prior = known.files.get(&f.portable_path);
            let tracks = prior.and_then(|p| known.tracks.get(&p.file_key));
            // A malformed/unreadable previous sidecar or an unwalked dependency is not evidence
            // that a whole-file recording has replaced its segments.
            if tracks.is_some_and(|ts| {
                ts.iter().any(|t| {
                    t.sidecar.as_ref().is_some_and(|path| {
                        invalid_sheets.contains(path)
                            || (!under_scanned_root(path)
                                && !sidecars
                                    .get(&f.portable_path)
                                    .is_some_and(|cs| cs.iter().any(|c| &c.path == path)))
                    })
                })
            }) {
                continue;
            }
            if let Some(tracks) = tracks {
                for target in tracks
                    .iter()
                    .filter_map(|t| t.sidecar.as_ref())
                    .filter_map(|sheet| targets_by_sheet.get(sheet))
                    .filter(|target| *target != &f.portable_path)
                {
                    moved_sheets
                        .entry(&f.portable_path)
                        .or_default()
                        .insert(target);
                }
            }
            let same_inputs = prior.is_some_and(|p| p.size == f.size && p.mtime_ms == f.mtime_ms)
                && tracks.is_some_and(|ts| {
                    let candidates = sidecars
                        .get(&f.portable_path)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    let choice = if candidates.is_empty() {
                        SheetMatch::None
                    } else if let Some(duration) = ts
                        .iter()
                        .filter_map(|t| t.backing_end)
                        .filter(|d| d.is_finite() && *d > 0.)
                        .reduce(f64::max)
                    {
                        match_sheets(candidates, duration)
                    } else {
                        return false;
                    };
                    // Legacy scans could index Vorbis tags without recording a duration.
                    // Refresh those rows on a normal scan even if the file did not change.
                    let missing_ogg_duration = f.abs_path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("ogg"))
                        && ts.iter().any(|t| t.slot == Slot::Whole
                            && !t.backing_end.is_some_and(|d| d.is_finite() && d > 0.0));
                    // Old M4A scans saved the container as MP4. A fresh probe saves
                    // AAC, ALAC or M4A, so even an unknown codec is only refreshed once.
                    let legacy_m4a = f.abs_path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("m4a"))
                        && ts.iter().any(|t| t.mp4_container_label);
                    !ts.is_empty()
                        && !missing_ogg_duration
                        && !legacy_m4a
                        && ts.iter().all(|t| t.has_identity_tags || !matches!(t.slot, Slot::Whole | Slot::Cue(..)))
                        && match choice {
                            SheetMatch::Unique(c) => {
                                known.sheets_by_path.get(&c.path).is_some_and(|saved| {
                                    saved.hash == c.hash
                                        && ts.iter().all(|t| {
                                            t.sidecar.as_ref() == Some(&c.path) && t.complete_range
                                        })
                                        && ts.len() == c.sheet.tracks.len()
                                })
                            }
                            SheetMatch::Ambiguous => ts.len() == 1 && ts[0].slot == Slot::Whole,
                            SheetMatch::None => ts.iter().all(|t| {
                                t.sidecar.is_none()
                                    && (!matches!(t.slot, Slot::Cue(_, _)) || t.complete_range)
                            }),
                        }
                });
            if options.mode == ScanMode::Full || !same_inputs {
                to_parse.push(f);
            } else {
                readable_inputs.insert(f.portable_path.as_str());
                summary.skipped_unchanged += 1;
                progress.checked_files += 1;
            }
        }

        // Bound each parallel batch so pause/cancel can settle before any subsequent write.
        let cover_dir = options.cover_cache_dir.clone();
        let mut physical_batch: Vec<PhysicalFileInput> = Vec::with_capacity(to_parse.len());
        let mut combined_tracks = Vec::new();
        let mut cue_sheets_batch = Vec::new();
        let mut stale_track_ids = Vec::new();
        let mut successful = Vec::new();

        progress.phase = ScanPhase::Parsing;
        observer.progress(progress.clone());
        for files in to_parse.chunks(32) {
            checkpoint!();
            let parsed_results: Vec<ParsedAudioResult> = files
                .par_iter()
                .map(|f| {
                    parse_single_audio_file(
                        f,
                        cover_dir.as_deref(),
                        self.sacd_probe.get().map(Arc::as_ref),
                        self.decoder_host.get().map(Arc::as_ref),
                        known.files.get(&f.portable_path),
                        sidecars
                            .get(&f.portable_path)
                            .map(Vec::as_slice)
                            .unwrap_or_default(),
                        &known,
                        locale,
                    )
                })
                .collect();
            for (f, res) in files.iter().zip(parsed_results) {
                progress.checked_files += 1;
                progress.metadata_attempts += 1;
                match res {
                    Ok(parsed) => {
                        readable_inputs.insert(f.portable_path.as_str());
                        successful.push((f.portable_path.as_str(), parsed));
                    }
                    Err(msg) => {
                        progress.failed_files += 1;
                        warn!(error = %msg, "audio tag scan failed");
                        summary.errors.push(msg);
                    }
                }
            }
            progress.current_path = files
                .last()
                .unwrap()
                .abs_path
                .to_string_lossy()
                .into_owned();
            observer.progress(progress.clone());
        }

        // A sheet may have changed its FILE directive. Until its new backing was actually
        // read, do not replace the previous segments with a whole-file row.
        for (path, parsed) in successful {
            if moved_sheets.get(path).is_some_and(|dependencies| {
                dependencies.iter().any(|p| !readable_inputs.contains(*p))
            }) {
                summary.errors.push(format!(
                    "{path}: changed CUE backing not readable in this scan"
                ));
                continue;
            }
            summary.parsed_files += 1;
            if parsed.cover_cached {
                summary.covers_cached += 1;
            }
            if let Some(cue) = parsed.cue {
                summary.cue_sheets_parsed += 1;
                cue_sheets_batch.push(cue);
            }
            stale_track_ids.extend(parsed.stale_ids);
            physical_batch.push(parsed.physical);
            combined_tracks.extend(parsed.tracks);
        }
        let mut missing_track_ids = Vec::new();
        if options.reconcile_removals {
            for (path, file) in &known.files {
                if (under_scanned_root(path)
                    || watched_paths.as_ref().is_some_and(|paths| paths.contains(path)))
                    && !active.contains(path.as_str())
                    // A disabled or not-yet-started decoder is not a file deletion.
                    && (is_supported_audio_path(Path::new(path)) || !Path::new(path).try_exists().unwrap_or(true))
                    && let Some(prior) = known.tracks.get(&file.file_key)
                {
                    missing_track_ids.extend(prior.iter().map(|t| t.id.clone()));
                }
            }
        }
        // Always prune already-indexed tracks whose path matches `library_exclusions`,
        // even in incremental mode or when `reconcile_removals` is false.
        let mut excluded_track_ids = Vec::new();
        if !exclusions.is_empty() {
            for tracks in known.tracks.values() {
                for track in tracks {
                    if !track.portable_path.is_empty()
                        && is_path_excluded(&track.portable_path, exclusions)
                    {
                        excluded_track_ids.push(track.id.clone());
                    }
                }
            }
        }
        missing_track_ids.extend(excluded_track_ids.iter().cloned());
        checkpoint!();
        progress.phase = ScanPhase::Writing;
        observer.progress(progress.clone());
        checkpoint!();
        if watched_paths.is_none() || !physical_batch.is_empty() {
            let (_, replaced) = commit_scanned_library_replacing(
                &self.db,
                &physical_batch,
                &cue_sheets_batch,
                &combined_tracks,
                &stale_track_ids,
            )?;
            summary.tracks_removed = replaced;
        }
        summary.tracks_upserted = combined_tracks.len();
        progress.parsed_files = progress.metadata_attempts;
        progress.persisted_tracks = summary.tracks_upserted;
        observer.progress(progress.clone());
        if !missing_track_ids.is_empty() {
            checkpoint!();
            progress.phase = ScanPhase::Reconciling;
            observer.progress(progress.clone());
            checkpoint!();
            missing_track_ids.sort();
            missing_track_ids.dedup();
            summary.tracks_removed += remove_tracks(&self.db, &missing_track_ids)?;
            if !excluded_track_ids.is_empty() {
                let excluded_file_keys: Vec<String> = known
                    .files
                    .iter()
                    .filter(|(path, _)| is_path_excluded(path, exclusions))
                    .map(|(_, info)| info.file_key.clone())
                    .collect();
                if !excluded_file_keys.is_empty() {
                    self.db.write(|tx| {
                        let mut del = tx.prepare_cached(
                            "DELETE FROM physical_files
                             WHERE file_key = ?1
                               AND NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = ?1)",
                        )?;
                        for fk in &excluded_file_keys {
                            del.execute([fk])?;
                        }
                        Ok(())
                    })?;
                }
            }
            self.record_removal_journal(&missing_track_ids)?;
        }
        observer.progress(progress);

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

    fn load_known_state(&self) -> CoreResult<KnownState> {
        self.db.read(|conn| KnownState::read(conn, None)).map_err(Into::into)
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

impl DiscoveredFile {
    fn new(abs_path: PathBuf, portable_path: String, metadata: &fs::Metadata) -> Self {
        let mtime_ms = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Self {
            abs_path,
            portable_path,
            size: metadata.len() as i64,
            mtime_ms,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
enum Slot {
    Whole,
    Cue(String, i64),
    Sacd(String),
    Unknown,
}
struct KnownTrack {
    id: String,
    portable_path: String,
    slot: Slot,
    sidecar: Option<String>,
    complete_range: bool,
    has_identity_tags: bool,
    mp4_container_label: bool,
    backing_end: Option<f64>,
}
struct KnownSheet {
    hash: String,
}
#[derive(Default)]
struct KnownState {
    exclusions: Vec<String>,
    files: HashMap<String, KnownFileInfo>,
    tracks: HashMap<String, Vec<KnownTrack>>,
    sheets_by_path: HashMap<String, KnownSheet>,
}
impl KnownState {
    fn read_watched(
        conn: &rusqlite::Connection,
        input: &watch_paths::WatchedFiles,
    ) -> twilight_db::DbResult<Option<Self>> {
        let scoped = Self::read(conn, Some(&input.paths))?;
        // The full pass reconciles sidecars and prunes excluded tracks across the library.
        if !scoped.exclusions.is_empty()
            || scoped.tracks.values().flatten().any(|t| t.sidecar.is_some())
            || input.has_indexed_descendants(conn)?
        {
            return Ok(None);
        }
        Ok(Some(scoped))
    }

    fn read(
        conn: &rusqlite::Connection,
        paths: Option<&HashSet<String>>,
    ) -> twilight_db::DbResult<Self> {
        let exclusions = conn
            .prepare_cached("SELECT path FROM library_exclusions")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|p| normalize_portable_library_path(&p))
            .filter(|p| !p.is_empty())
            .collect();
        let mut state = Self {
            exclusions,
            ..Default::default()
        };
        // The input list drives indexed probes. Paths are already in the catalog's portable form.
        let (file_sql, file_args) = if let Some(paths) = paths {
            (
                if cfg!(windows) {
                    "SELECT f.portable_path, f.file_key, f.size, f.mtime_ms, f.root_id
                     FROM json_each(?1) AS p CROSS JOIN physical_files f
                     ON f.portable_path = p.value COLLATE NOCASE"
                } else {
                    "SELECT f.portable_path, f.file_key, f.size, f.mtime_ms, f.root_id
                     FROM json_each(?1) AS p CROSS JOIN physical_files f
                     ON f.portable_path = p.value"
                },
                vec![serde_json::to_string(paths)?],
            )
        } else {
            (
                "SELECT portable_path, file_key, size, mtime_ms, root_id FROM physical_files",
                Vec::new(),
            )
        };
        let mut files = conn.prepare_cached(file_sql)?;
        for row in files.query_map(rusqlite::params_from_iter(&file_args), |r| {
            Ok((
                scan_path(&r.get::<_, String>(0)?),
                KnownFileInfo {
                    file_key: r.get(1)?,
                    size: r.get(2)?,
                    mtime_ms: r.get(3)?,
                    root_id: r.get(4)?,
                },
            ))
        })? {
            let (path, file) = row?;
            state.files.insert(path, file);
        }

        if paths.is_none() {
            let mut sheets = conn.prepare_cached("SELECT cue_path, cue_hash FROM cue_sheets")?;
            for row in sheets.query_map([], |r| {
                Ok((
                    scan_path(&r.get::<_, String>(0)?),
                    KnownSheet { hash: r.get(1)? },
                ))
            })? {
                let (path, sheet) = row?;
                state.sheets_by_path.insert(path, sheet);
            }
        }
        // Only fetch the discriminator, not entire raw tags/covers for every local track.
        let (sources, track_args) = if paths.is_some() {
            (
                "json_each(?1) AS f CROSS JOIN tracks t ON t.file_key = f.value",
                vec![serde_json::to_string(
                    &state.files.values().map(|f| &f.file_key).collect::<Vec<_>>(),
                )?],
            )
        } else {
            ("tracks t", Vec::new())
        };
        let sql = format!("SELECT t.file_key,t.id,t.cue_sheet_key,t.cue_track_no,t.sacd_iso_track,
            COALESCE(json_extract(e.source_payload_json,'$.sacdSource'),json_extract(e.source_payload_json,'$.subTrack')),
            COALESCE(c.cue_path,json_extract(e.source_payload_json,'$.cueSheetPath')),
            json_type(e.source_payload_json,'$.cueRange.startSeconds') IN ('real','integer') AND
            json_type(e.source_payload_json,'$.cueRange.endSeconds') IN ('real','integer') AND
            json_type(e.source_payload_json,'$.cueRange.pregapSeconds') IN ('real','integer') AND
            json_type(e.source_payload_json,'$.cueRange.virtualPregapSeconds') IN ('real','integer') AND
            json_type(e.source_payload_json,'$.cueRange.sourcePregapSeconds') IN ('real','integer'),
            t.portable_path,t.cue_start_sec,t.track_number,t.duration,t.cue_end_sec,
            json_extract(e.source_payload_json,'$.identityTags.version') IS 1 AND
            (t.portable_path NOT LIKE '%.m4a' OR t.cue_track_no IS NOT NULL OR
             json_extract(e.source_payload_json,'$.mp4IdentityRevision') IS 2),
            t.codec IS 'MP4' COLLATE NOCASE
            FROM {sources} LEFT JOIN cue_sheets c ON c.cue_key=t.cue_sheet_key
            LEFT JOIN track_ext e ON e.track_id=t.id WHERE t.source='local'");
        let mut tracks = conn.prepare_cached(&sql)?;
        for row in tracks.query_map(rusqlite::params_from_iter(&track_args), |r| {
            let key: Option<String> = r.get(2)?;
            let number: Option<i64> = r.get(3)?;
            let program: Option<String> = r.get(5)?;
            let backing = scan_path(&r.get::<_, String>(8)?);
            let sheet = r.get::<_, Option<String>>(6)?.map(|path| scan_path(&path));
            let embedded = key.as_ref().is_some_and(|k| k.starts_with("cue:emb:"))
                || sheet.as_ref() == Some(&backing);
            let slot = if key.is_some() || number.is_some() || r.get::<_, Option<f64>>(9)?.is_some()
            {
                Slot::Cue(
                    if embedded {
                        backing.clone()
                    } else {
                        sheet.clone().or(key).unwrap_or_default()
                    },
                    number.or(r.get(10)?).unwrap_or(0),
                )
            } else if let Some(program) = program {
                Slot::Sacd(sacd_slot(&program))
            } else if r.get::<_, Option<i64>>(4)?.is_some() {
                Slot::Unknown
            } else {
                Slot::Whole
            };
            let backing_end = match slot {
                Slot::Whole => r.get(11)?,
                Slot::Cue(..) => r.get(12)?,
                _ => None,
            };
            let track = KnownTrack {
                backing_end,
                id: r.get(1)?,
                portable_path: backing,
                slot,
                sidecar: sheet.filter(|_| !embedded),
                complete_range: r.get::<_, Option<bool>>(7)?.unwrap_or(false),
                has_identity_tags: r.get(13)?,
                mp4_container_label: r.get(14)?,
            };
            Ok((r.get::<_, String>(0)?, track))
        })? {
            let (file, track) = row?;
            state.tracks.entry(file).or_default().push(track);
        }
        Ok(state)
    }
}
fn scan_path(raw: &str) -> String {
    let p = normalize_portable_library_path(raw);
    if cfg!(windows) { p.to_lowercase() } else { p }
}
fn sacd_slot(raw: &str) -> String {
    if let Some((_, query)) = raw.split_once('?') {
        let get = |key: &str| {
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
        };
        if let (Some(area), Some(track)) = (get("area"), get("track")) {
            return format!("{}:{track}", area.to_ascii_lowercase());
        }
    }
    raw.to_owned()
}
#[derive(Clone)]
struct KnownFileInfo {
    file_key: String,
    root_id: Option<String>,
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
    physical: PhysicalFileInput,
    summary: ParsedAudioMetaSummary,
    tracks: Vec<TrackInput>,
    cover_cached: bool,
    cue: Option<CueSheetInput>,
    stale_ids: Vec<String>,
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
    decoder_host: Option<&PluginDecoderHost>,
    prior: Option<&KnownFileInfo>,
    sidecars: &[PreparedCue],
    known: &KnownState,
    locale: AppLocale,
) -> ParsedAudioResult {
    // Do not change native IDs for previously unseen paths: case folding is for matching only.
    let original = normalize_portable_library_path(&file.abs_path.to_string_lossy());
    let file_key = compute_stable_hex_id("file:", &original);
    let mut parsed = extract_audio(
        file,
        cover_cache_dir,
        sacd_probe,
        decoder_host,
        file_key,
        sidecars,
        locale,
    )?;
    parsed.physical.root_id = prior.and_then(|p| p.root_id.clone());
    let previous = prior
        .and_then(|p| known.tracks.get(&p.file_key))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let sidecar = match match_sheets(sidecars, parsed.summary.duration_seconds) {
        SheetMatch::Unique(sheet) => {
            let (cue, segments) = render_sidecar(sheet, &parsed.summary)?;
            parsed.cue = Some(cue);
            parsed.tracks = segments;
            Some(sheet)
        }
        SheetMatch::Ambiguous => None, // Electron keeps the physical track; the filename is not a tiebreaker.
        SheetMatch::None
            if !sidecars.is_empty() && previous.iter().any(|t| t.sidecar.is_some()) =>
        {
            return Err(format!(
                "{}: no readable CUE partition for previous segments",
                file.abs_path.display()
            ));
        }
        SheetMatch::None => None,
    };
    let mut seen = HashSet::new();
    if previous
        .iter()
        .any(|p| matches!(p.slot, Slot::Sacd(_) | Slot::Unknown))
        && parsed.tracks.iter().all(|t| t.sacd_iso_track.is_none())
    {
        return Err(format!(
            "{}: SACD programme list is unavailable",
            file.abs_path.display()
        ));
    }
    for track in &mut parsed.tracks {
        let raw: Option<serde_json::Value> = track
            .source_payload_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| format!("{e}"))?;
        let slot = if let Some(n) = track.cue_track_no {
            Slot::Cue(
                sidecar
                    .map(|s| s.path.clone())
                    .unwrap_or_else(|| file.portable_path.clone()),
                n,
            )
        } else if track.sacd_iso_track.is_some() {
            let sub = raw
                .as_ref()
                .and_then(|v| v["sacdSource"].as_str().or_else(|| v["subTrack"].as_str()))
                .ok_or("SACD source is missing")?;
            Slot::Sacd(sacd_slot(sub))
        } else {
            Slot::Whole
        };
        if !seen.insert(slot) {
            return Err(format!(
                "{}: duplicate physical segment",
                file.abs_path.display()
            ));
        }
    }
    parsed.stale_ids = previous
        .iter()
        .filter(|t| !matches!(t.slot, Slot::Unknown) && !seen.contains(&t.slot))
        .map(|t| t.id.clone())
        .collect();
    Ok(parsed)
}

fn extract_audio(
    file: &DiscoveredFile,
    cover_cache_dir: Option<&Path>,
    sacd_probe: Option<&dyn SacdIsoProbe>,
    decoder_host: Option<&PluginDecoderHost>,
    file_key: String,
    sidecars: &[PreparedCue],
    locale: AppLocale,
) -> ParsedAudioResult {
    let abs_str = file.abs_path.to_string_lossy().into_owned();
    let original_path = normalize_portable_library_path(&abs_str);

    if !is_supported_audio_path(&file.abs_path) {
        let raw = decoder_host.ok_or("decoder unavailable")?.probe(&file.abs_path)
            .map_err(|e| format!("{}: decoder probe: {e}", file.abs_path.display()))?;
        let meta = decoder_audio_metadata(file, raw)
            .map_err(|e| format!("{}: {e}", file.abs_path.display()))?;
        return build_audio_from_metadata(file, cover_cache_dir, file_key, original_path, sidecars, meta);
    }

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
                        &format!("{}:{}", original_path, sub.sub_track),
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
                            "subTrack": sub.source_uri.as_ref().unwrap_or(&sub.sub_track),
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
                physical,
                summary,
                tracks,
                cover_cached: false,
                cue: None,
                stale_ids: Vec::new(),
            });
        }
    }

    let meta =
        read_audio_metadata(&file.abs_path, cover_cache_dir.is_some()).map_err(|e| match e {
            twilight_media::MediaError::Tag { path, message } => {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                match locale {
                    AppLocale::ZhCn => format!("无法解析 {name}：{message}"),
                    AppLocale::EnUs => format!("Failed to parse {name}: {message}"),
                }
            }
            other => format!("{}: {other}", file.abs_path.display()),
        })?;
    build_audio_from_metadata(
        file,
        cover_cache_dir,
        file_key,
        original_path,
        sidecars,
        meta,
    )
}

fn build_audio_from_metadata(
    file: &DiscoveredFile,
    cover_cache_dir: Option<&Path>,
    file_key: String,
    original_path: String,
    sidecars: &[PreparedCue],
    meta: AudioMetadata,
) -> ParsedAudioResult {
    let abs_str = file.abs_path.to_string_lossy().into_owned();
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
        && matches!(
            match_sheets(sidecars, meta.duration_seconds),
            SheetMatch::None
        ) {
        let sheet = twilight_media::cue::parse_cue_sheet(
            embedded_cue,
            twilight_media::cue::CueEncoding::Utf8,
        )
        .map_err(|e| format!("{}: {e}", file.abs_path.display()))?;
        validate_ranges(&sheet, meta.duration_seconds)
            .map_err(|e| format!("{}: {e}", file.abs_path.display()))?;
        let cue_key = compute_stable_hex_id("cue:emb:", &original_path);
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
            id: compute_stable_hex_id("local:", &original_path),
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
            source_payload_json: Some(serde_json::json!({
                "nativeFileArtistNames": meta.artists,
                "identityTags": catalog_tags(&meta.identity_tags),
                // 2: store song and artist IDs wider than four bytes are read.
                "mp4IdentityRevision": 2,
            }).to_string()),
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
        physical,
        summary,
        tracks,
        cover_cached,
        cue: None,
        stale_ids: Vec::new(),
    })
}

fn decoder_value_u64(value: &serde_json::Value, key: &str) -> Option<u64> {
    value
        .get(key)
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
}

fn decoder_value_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn decoder_cover(value: &serde_json::Value) -> Option<twilight_media::tags::ExtractedCover> {
    let mime = value
        .get("mimeType")
        .or_else(|| value.get("mime"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("image/jpeg")
        .to_string();
    let data = value.get("data")?;
    let bytes = if let Some(encoded) = data.as_str() {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(encoded).ok()?
    } else {
        data.as_array()?
            .iter()
            .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
            .collect::<Option<Vec<_>>>()?
    };
    (!bytes.is_empty()).then_some(twilight_media::tags::ExtractedCover {
        mime_type: mime,
        data: bytes,
        pic_type: "FrontCover".to_string(),
    })
}

fn decoder_audio_metadata(
    file: &DiscoveredFile,
    raw: serde_json::Value,
) -> Result<AudioMetadata, String> {
    let metadata = raw.get("metadata").unwrap_or(&raw);
    let format = decoder_value_string(metadata, "format")
        .or_else(|| decoder_value_string(&raw, "format"))
        .or_else(|| {
            file.abs_path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_uppercase())
        });
    let duration_seconds = decoder_value_u64(metadata, "durationMs")
        .or_else(|| decoder_value_u64(&raw, "durationMs"))
        .map(|v| v as f64 / 1000.0)
        .or_else(|| metadata.get("durationSeconds").and_then(|v| v.as_f64()))
        .or_else(|| raw.get("durationSeconds").and_then(|v| v.as_f64()))
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| "decoder probe did not return durationMs or durationSeconds".to_string())?;
    let title = decoder_value_string(metadata, "title").unwrap_or_default();
    let artist = decoder_value_string(metadata, "artist").unwrap_or_default();
    let album = decoder_value_string(metadata, "album").unwrap_or_default();
    let album_artist = decoder_value_string(metadata, "albumArtist");
    let genre = decoder_value_string(metadata, "genre");
    let release_date = decoder_value_string(metadata, "releaseDate")
        .or_else(|| decoder_value_string(metadata, "year"));
    let year = release_date.as_deref().and_then(|v| v.get(..4)).and_then(|v| v.parse().ok());
    let cover = metadata
        .get("cover")
        .or_else(|| raw.get("cover"))
        .and_then(decoder_cover);
    let artists = metadata
        .get("artists")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(AudioMetadata {
        title,
        artist,
        artists,
        album,
        album_artist,
        album_artists: Vec::new(),
        release_date,
        year,
        genre,
        genres: Vec::new(),
        composer: None,
        conductor: None,
        lyricist: None,
        work: None,
        movement: None,
        disc_subtitle: None,
        comment: None,
        bpm: None,
        initial_key: None,
        isrc: None,
        track_number: decoder_value_u64(metadata, "trackNumber").and_then(|v| u32::try_from(v).ok()),
        track_total: decoder_value_u64(metadata, "trackTotal").and_then(|v| u32::try_from(v).ok()),
        disc_number: decoder_value_u64(metadata, "discNumber").and_then(|v| u32::try_from(v).ok()),
        disc_total: decoder_value_u64(metadata, "discTotal").and_then(|v| u32::try_from(v).ok()),
        duration_seconds,
        format,
        sample_rate: decoder_value_u64(metadata, "sampleRate").and_then(|v| u32::try_from(v).ok()),
        bitrate: decoder_value_u64(metadata, "bitrate").and_then(|v| u32::try_from(v).ok()),
        bit_depth: decoder_value_u64(metadata, "bitDepth").and_then(|v| u16::try_from(v).ok()),
        channels: decoder_value_u64(metadata, "channels").and_then(|v| u8::try_from(v).ok()),
        replay_gain: ReplayGainTags::default(),
        embedded_cue_sheet: None,
        embedded_lyrics: None,
        cover,
        audio_fingerprint: None,
        ncm_identity: None,
        identity_tags: TrackIdentityTags::new(TrackIdentityScope::AudioFile),
    })
}

// The matcher consumes native IDs as strings and durations in seconds. Never
// promote an incomplete file credit to an explicit identity.
fn catalog_tags(tags: &TrackIdentityTags) -> serde_json::Value {
    use serde_json::json;
    let mut value = json!(tags);
    if let Some(n) = &tags.ncm {
        value.as_object_mut().unwrap().remove("ncm");
        let artists: Option<Vec<_>> = n.artists.iter().map(|a| {
            Some(json!({"id": a.id?.to_string(), "name": a.name}))
        }).collect();
        if let (Some(release), Some(title), Some(album), Some(ms), Some(artists)) =
            (n.album_id, &n.music_name, &n.album, n.duration_ms, artists)
            && !artists.is_empty()
        {
            value["ncm"] = json!({"recordingId": n.music_id.to_string(),
                "releaseId": release.to_string(), "title": title, "album": album,
                "durationSeconds": ms as f64 / 1000., "artists": artists});
        }
    }
    value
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

struct PreparedCue {
    path: String,
    abs_path: PathBuf,
    audio_path: PathBuf,
    backing: String,
    key: String,
    hash: String,
    mtime_ms: i64,
    sheet: ParsedCueSheet,
}
enum SheetMatch<'a> {
    None,
    Unique(&'a PreparedCue),
    Ambiguous,
}
fn match_sheets(sheets: &[PreparedCue], duration: f64) -> SheetMatch<'_> {
    // Count definitions that resolve against this audio's duration, not every .cue filename.
    let mut valid = sheets
        .iter()
        .filter(|cue| validate_ranges(&cue.sheet, duration).is_ok());
    match (valid.next(), valid.next()) {
        (Some(cue), None) => SheetMatch::Unique(cue),
        (Some(_), Some(_)) => SheetMatch::Ambiguous,
        _ => SheetMatch::None,
    }
}
fn prepare_cue(cue: &DiscoveredFile, extensions: &[&str]) -> Result<Option<PreparedCue>, String> {
    if cue.size > twilight_media::cue::MAX_CUE_BYTES as i64 {
        return Err(format!("{}: CUE sheet too large", cue.abs_path.display()));
    }
    let bytes = fs::read(&cue.abs_path).map_err(|e| format!("{}: {e}", cue.abs_path.display()))?;
    let sheet =
        decode_and_parse_cue(&bytes).map_err(|e| format!("{}: {e}", cue.abs_path.display()))?;
    if sheet.file_refs.len() != 1 || sheet.tracks.is_empty() {
        return Err(format!(
            "{}: expected one audio file and playable CUE tracks",
            cue.abs_path.display()
        ));
    }
    let audio_path = resolve_cue_audio_path(
        cue.abs_path.parent().unwrap_or_else(|| Path::new("")),
        &sheet.file_refs[0],
        extensions,
    )
    .map_err(|e| format!("{}: {e}", cue.abs_path.display()))?;
    // Source discovery is per audio directory. A parent sheet cannot govern a child file,
    // even when the relative FILE path would resolve inside an authorized music root.
    if audio_path.parent() != cue.abs_path.parent() {
        return Ok(None);
    }
    if !audio_path.is_file() {
        return Err(format!(
            "{}: missing CUE backing {}",
            cue.abs_path.display(),
            audio_path.display()
        ));
    }
    let hash = Sha256::digest(&bytes)[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let key = compute_stable_hex_id(
        "cue:",
        &normalize_portable_library_path(&cue.abs_path.to_string_lossy()),
    );
    Ok(Some(PreparedCue {
        path: cue.portable_path.clone(),
        abs_path: cue.abs_path.clone(),
        backing: scan_path(&audio_path.to_string_lossy()),
        audio_path,
        key,
        hash,
        mtime_ms: cue.mtime_ms,
        sheet,
    }))
}

fn validate_ranges(sheet: &ParsedCueSheet, duration: f64) -> Result<(), String> {
    if sheet.file_refs.len() != 1 {
        return Err("expected a single-file CUE sheet".into());
    }
    let mut prev = None;
    let mut nums = HashSet::new();
    for t in &sheet.tracks {
        let start = t.index01_seconds.ok_or("missing CUE INDEX 01")?;
        if !start.is_finite()
            || start < 0.
            || t.file_ref.is_none()
            || t.index00_seconds.is_some_and(|index00| index00 > start)
            || !duration.is_finite()
            || start >= duration
            || prev.is_some_and(|n| n >= start)
            || !(1..=99).contains(&t.track_number)
            || !nums.insert(t.track_number)
        {
            return Err("invalid CUE range or duplicate track number".into());
        }
        prev = Some(start);
    }
    if prev.is_none() {
        return Err("empty CUE track list".into());
    }
    Ok(())
}

// Source scan results always carry all five properties, including measured zero gaps.
// Property order is part of the original JS catalog/queue key.
fn range_payload(sheet_path: &Path, range: &twilight_media::cue::CueRange, tags: &TrackIdentityTags) -> String {
    serde_json::json!({"identityTags":catalog_tags(tags),"cueSheetPath":sheet_path.to_string_lossy(),"cueRange":{
        "startSeconds":range.start_seconds, "endSeconds":range.end_seconds,
        "pregapSeconds":range.pregap_seconds,"virtualPregapSeconds":range.virtual_pregap_seconds,
        "sourcePregapSeconds":range.source_pregap_seconds
    }})
    .to_string()
}
fn render_sidecar(
    cue: &PreparedCue,
    meta: &ParsedAudioMetaSummary,
) -> Result<(CueSheetInput, Vec<TrackInput>), String> {
    let sheet = &cue.sheet;
    let file_key = &meta.file_key;
    let cue_key = &cue.key;
    let audio_path = &cue.audio_path;
    validate_ranges(sheet, meta.duration_seconds)
        .map_err(|e| format!("{}: {e}", cue.abs_path.display()))?;
    let base = CueBaseTrackMetadata {
        title: Some(meta.title.clone()),
        artist: Some(meta.artist.clone()),
        album: Some(meta.album.clone()),
        album_artist: Some(meta.album_artist.clone()),
        disc_subtitle: None,
        date: meta.release_date.clone(),
        genre: Some(meta.genre.clone()),
        replay_gain: meta.replay_gain,
    };
    let resolved = resolve_cue_tracks(
        sheet,
        &cue.abs_path,
        audio_path,
        meta.duration_seconds,
        &base,
    );
    if resolved.len() != sheet.tracks.len() {
        return Err(format!(
            "{}: incomplete CUE partition",
            cue.abs_path.display()
        ));
    }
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
        cue_path: cue.abs_path.to_string_lossy().into_owned(),
        cue_mtime_ms: cue.mtime_ms,
        cue_hash: cue.hash.clone(),
        encoding: format!("{:?}", sheet.encoding),
        raw_meta_json,
        track_count: resolved.len() as i64,
    };

    let segments: Vec<TrackInput> = resolved
        .into_iter()
        .map(|seg| {
            let audio_str = audio_path.to_string_lossy();
            let cue_str = cue.abs_path.to_string_lossy();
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
                sample_rate: meta.sample_rate,
                bits_per_sample: meta.bits_per_sample,
                channels: meta.channels,
                bitrate: meta.bitrate,
                codec: meta.codec.clone(),
                is_lossless: meta.is_lossless,
                is_hi_res: meta.is_hi_res,
                cue_sheet_key: Some(cue_key.clone()),
                cue_track_no: Some(i64::from(seg.track_number)),
                source_payload_json: Some(range_payload(&cue.abs_path, &seg.cue_range, &seg.identity_tags)),
                cue_start_sec: Some(seg.cue_range.start_seconds),
                cue_end_sec: seg.cue_range.end_seconds,
                file_path: audio_path.to_string_lossy().into_owned(),
                cover_ref: meta.cover_ref.clone(),
                replaygain_json: rg_json,
                ..Default::default()
            }
        })
        .collect();

    Ok((cue_input, segments))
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
                source_payload_json: Some(range_payload(cue_or_container_path, &seg.cue_range, &seg.identity_tags)),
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

/// Synchronizes SQLite `library_exclusions` merged with `extra` paths into the live watcher.
pub fn sync_watcher_exclusions(
    db: &TwilightDb,
    watcher: &LibraryWatcherService,
    extra: &[String],
) -> CoreResult<Vec<String>> {
    watcher.sync_exclusions_from_db(db, extra)
}

/// Removes `track_ids` from the library database (optionally adding their paths to
/// `library_exclusions`) and immediately syncs the live watcher exclusion set when provided.
pub fn remove_tracks_with_exclusion(
    db: &TwilightDb,
    watcher: Option<&LibraryWatcherService>,
    track_ids: &[String],
    add_to_exclusions: bool,
    reason: &str,
) -> CoreResult<RemoveTracksResult> {
    let result = remove_tracks_from_library(db, track_ids, add_to_exclusions, reason)?;
    if add_to_exclusions
        && !result.excluded_paths.is_empty()
        && let Some(w) = watcher
    {
        w.sync_exclusions_from_db(db, &[])?;
    }
    Ok(result)
}

/// Removes a single exclusion path from SQLite and updates the live watcher when provided.
pub fn restore_exclusion(
    db: &TwilightDb,
    watcher: Option<&LibraryWatcherService>,
    path: &str,
) -> CoreResult<bool> {
    let removed = remove_exclusion(db, path)?;
    if removed && let Some(w) = watcher {
        w.sync_exclusions_from_db(db, &[])?;
    }
    Ok(removed)
}

/// Clears all exclusions from SQLite and updates the live watcher when provided.
pub fn clear_all_exclusions(
    db: &TwilightDb,
    watcher: Option<&LibraryWatcherService>,
) -> CoreResult<usize> {
    let cleared = clear_exclusions(db)?;
    if cleared > 0 && let Some(w) = watcher {
        w.sync_exclusions_from_db(db, &[])?;
    }
    Ok(cleared)
}

/// Moves existing files (or directories) in `paths` to the OS Recycle Bin without UI popups.
///
/// Missing paths are ignored gracefully; returns the subset of `paths` that existed and were
/// successfully moved to the trash.
pub fn move_files_to_trash(paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>> {
    move_files_to_trash_for(paths, AppLocale::ZhCn)
}

pub fn move_files_to_trash_for(paths: &[PathBuf], locale: AppLocale) -> CoreResult<Vec<PathBuf>> {
    let mut moved = Vec::new();
    let mut seen = HashSet::new();

    for path in paths {
        if !path.exists() {
            continue;
        }
        let dedup_key = scan_path(&path.to_string_lossy());
        if !seen.insert(dedup_key) {
            continue;
        }
        move_single_path_to_trash(path, locale)?;
        moved.push(path.clone());
    }
    Ok(moved)
}

#[cfg(windows)]
fn move_single_path_to_trash(path: &Path, locale: AppLocale) -> CoreResult<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[cfg(target_pointer_width = "64")]
    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: *mut core::ffi::c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut core::ffi::c_void,
        lpsz_progress_title: *const u16,
    }

    #[cfg(target_pointer_width = "32")]
    #[repr(C, packed(1))]
    struct ShFileOpStructW {
        hwnd: *mut core::ffi::c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut core::ffi::c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 0x0003;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let raw = abs.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(&raw);
    let mut win_path = stripped.replace('/', "\\");
    while win_path.len() > 3 && win_path.ends_with('\\') {
        win_path.pop();
    }

    let mut wide: Vec<u16> = OsStr::new(&win_path).encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let mut op = ShFileOpStructW {
        hwnd: core::ptr::null_mut(),
        w_func: FO_DELETE,
        p_from: wide.as_ptr(),
        p_to: core::ptr::null(),
        f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
        f_any_operations_aborted: 0,
        h_name_mappings: core::ptr::null_mut(),
        lpsz_progress_title: core::ptr::null(),
    };

    // SAFETY: `op` is a valid Win32 `SHFILEOPSTRUCTW` with double-null-terminated UTF-16 `p_from`.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.f_any_operations_aborted != 0 {
        return Err(CoreError::Io(std::io::Error::other(match locale {
            AppLocale::ZhCn => format!("移至回收站失败（错误码 {rc}）：{}", path.display()),
            AppLocale::EnUs => format!(
                "Failed to move to Recycle Bin (error code {rc}): {}",
                path.display()
            ),
        })));
    }
    Ok(())
}

#[cfg(not(windows))]
fn move_single_path_to_trash(path: &Path, _locale: AppLocale) -> CoreResult<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}
