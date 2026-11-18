//! Unified `AppCore` application orchestrator uniting `TwilightDb`, `SettingsStore`,
//! `LibraryScanner` + `%APPDATA%\TwilightEcho` legacy incremental sync, `LibraryWatcherService`,
//! `PlaybackCoordinator`, `NavigationController`, `LyricsSessionController`,
//! `ListeningStatsService`, and locale-reactive `Translator`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use tae::Engine;
use tracing::{info, warn};
use twilight_db::personal::get_app_kv_domain;
use twilight_db::pool::CheckpointMode;
use twilight_db::{
    LegacySyncReport, TwilightDb, detect_legacy_userdata_dir, sync_from_legacy_userdata,
};

use crate::analytics::ListeningStatsService;
use crate::analytics::LyricsSessionController;
use crate::error::CoreResult;
use crate::i18n::{AppLocale, Translator, resolve_locale};
use crate::navigation::{
    CommandPaletteAction, CommandPaletteContext, CommandPaletteRegistry, NavigationController,
    NavigationPageDefinition, build_navigation_pages,
};
use crate::playback::{NativeAudioStack, PlaybackCoordinator, PlaybackWorkspacePersistence};
use crate::scanner::{LibraryScanner, ScanMode, ScanOptions, ScanSummary, TaeSacdIsoProbe};
use crate::settings::{AppSettings, SettingsStore};
use crate::watcher::{DEFAULT_WATCH_DEBOUNCE, LibraryWatcherService};

/// Standard filesystem paths resolved for an [`AppCore`] runtime instance.
#[derive(Debug, Clone)]
pub struct AppCorePaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub cover_cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    pub playback_session_path: PathBuf,
    pub queue_workspace_path: PathBuf,
    pub lyrics_management_path: PathBuf,
    pub legacy_userdata_dir: Option<PathBuf>,
}

impl AppCorePaths {
    /// Builds canonical file paths under `data_dir` and `cache_dir`, auto-detecting legacy
    /// `%APPDATA%\TwilightEcho` user data when present on disk.
    pub fn from_dirs(data_dir: impl AsRef<Path>, cache_dir: impl AsRef<Path>) -> Self {
        let data_dir = data_dir.as_ref().to_path_buf();
        let cache_dir = cache_dir.as_ref().to_path_buf();
        Self {
            cover_cache_dir: cache_dir.join("cover-cache"),
            db_path: data_dir.join("twilight.sqlite"),
            settings_path: data_dir.join("settings.json"),
            playback_session_path: data_dir.join("playback-session.json"),
            queue_workspace_path: data_dir.join("queue-workspace.json"),
            lyrics_management_path: data_dir.join("lyrics-management.json"),
            legacy_userdata_dir: detect_legacy_userdata_dir(),
            data_dir,
            cache_dir,
        }
    }

    /// Creates a self-contained directory layout under `root_dir` with legacy auto-detection
    /// disabled unless explicitly attached via [`Self::with_legacy_userdata_dir`].
    pub fn isolated(root_dir: impl AsRef<Path>) -> Self {
        let root = root_dir.as_ref();
        let mut paths = Self::from_dirs(root.join("data"), root.join("cache"));
        paths.legacy_userdata_dir = None;
        paths
    }

    /// Attaches an explicit legacy Electron `userData` directory (`%APPDATA%\TwilightEcho`).
    pub fn with_legacy_userdata_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.legacy_userdata_dir = Some(dir.as_ref().to_path_buf());
        self
    }
}

/// Top-level Twilight Echo Rust core service container owned by desktop shells and UI crates.
pub struct AppCore {
    paths: AppCorePaths,
    db: TwilightDb,
    settings: Arc<SettingsStore>,
    scanner: Arc<LibraryScanner>,
    watcher: Arc<LibraryWatcherService>,
    playback: Arc<PlaybackCoordinator>,
    navigation: Arc<RwLock<NavigationController>>,
    lyrics: Arc<LyricsSessionController>,
    stats: Arc<ListeningStatsService>,
    system_locale_hint: RwLock<Option<String>>,
    last_legacy_sync: RwLock<Option<LegacySyncReport>>,
}

impl AppCore {
    /// Bootstraps all Twilight Echo persistence, scanning, watching, lyrics, stats,
    /// navigation, and playback subsystems.
    ///
    /// When `legacy_sync_on_boot` is `true` and `paths.legacy_userdata_dir` resolves to an
    /// existing Electron `TwilightEcho` directory, incremental watermarked sync runs automatically
    /// at startup without modifying the legacy files.
    pub fn bootstrap(
        paths: AppCorePaths,
        engine: Option<Arc<Engine>>,
        legacy_sync_on_boot: bool,
    ) -> CoreResult<Arc<Self>> {
        fs::create_dir_all(&paths.data_dir)?;
        fs::create_dir_all(&paths.cache_dir)?;
        fs::create_dir_all(&paths.cover_cache_dir)?;

        let settings_existed_before_boot = paths.settings_path.exists();
        let db = TwilightDb::open(&paths.db_path)?;
        let settings = Arc::new(SettingsStore::load_or_default(
            &paths.settings_path,
            &paths.cache_dir,
        )?);

        let mut legacy_report = None;
        if legacy_sync_on_boot
            && let Some(ref legacy_dir) = paths.legacy_userdata_dir
            && legacy_dir.exists()
        {
            match sync_from_legacy_userdata(&db, Some(legacy_dir.as_path())) {
                Ok(report) => {
                    info!(
                        tracks = report.tracks_synced,
                        playlists = report.playlists_synced,
                        cues = report.cues_synced,
                        "completed legacy TwilightEcho incremental sync"
                    );
                    if !settings_existed_before_boot
                        && let Ok(Some((_, kv_json))) = get_app_kv_domain(&db, "settings")
                    {
                        let _ = settings.import_legacy_json(&kv_json);
                    }
                    legacy_report = Some(report);
                }
                Err(err) => {
                    warn!(error = %err, "legacy TwilightEcho incremental sync failed; continuing boot");
                }
            }
        }

        let current_settings = settings.snapshot();

        let scanner = if let Some(ref eng) = engine {
            Arc::new(
                LibraryScanner::new(db.clone())
                    .with_sacd_probe(Arc::new(TaeSacdIsoProbe::new(Arc::clone(eng)))),
            )
        } else {
            Arc::new(LibraryScanner::new(db.clone()))
        };

        let watcher = Arc::new(LibraryWatcherService::start(DEFAULT_WATCH_DEBOUNCE, None)?);
        watcher.set_exclusions(current_settings.library_exclusions.clone());
        if current_settings.watch_library {
            let roots: Vec<PathBuf> = current_settings
                .library_folders
                .iter()
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .collect();
            if !roots.is_empty() {
                let _ = watcher.apply_roots(&roots);
            }
        }

        let persistence = PlaybackWorkspacePersistence::new(
            &paths.playback_session_path,
            &paths.queue_workspace_path,
        );
        let native_stack = engine.map(NativeAudioStack::from_engine);
        let playback = Arc::new(PlaybackCoordinator::new(
            db.clone(),
            native_stack,
            persistence,
            &current_settings,
        )?);
        let _ = playback.restore_playback_session(current_settings.playback_resume_mode);

        let lyrics = Arc::new(LyricsSessionController::load_or_default(
            db.clone(),
            &paths.lyrics_management_path,
        )?);
        let stats = Arc::new(ListeningStatsService::new(db.clone()));
        let navigation = Arc::new(RwLock::new(NavigationController::new()));

        Ok(Arc::new(Self {
            paths,
            db,
            settings,
            scanner,
            watcher,
            playback,
            navigation,
            lyrics,
            stats,
            system_locale_hint: RwLock::new(None),
            last_legacy_sync: RwLock::new(legacy_report),
        }))
    }

    /// Returns resolved paths used by this instance.
    pub fn paths(&self) -> &AppCorePaths {
        &self.paths
    }

    /// Underlying SQLite database handle.
    pub fn db(&self) -> &TwilightDb {
        &self.db
    }

    /// Settings repository.
    pub fn settings(&self) -> &Arc<SettingsStore> {
        &self.settings
    }

    /// Multi-threaded local library scanner.
    pub fn scanner(&self) -> &Arc<LibraryScanner> {
        &self.scanner
    }

    /// Filesystem watcher service.
    pub fn watcher(&self) -> &Arc<LibraryWatcherService> {
        &self.watcher
    }

    /// Unified playback & native audio coordinator.
    pub fn playback(&self) -> &Arc<PlaybackCoordinator> {
        &self.playback
    }

    /// Shared navigation state controller.
    pub fn navigation(&self) -> &Arc<RwLock<NavigationController>> {
        &self.navigation
    }

    /// Lyrics session & offset controller.
    pub fn lyrics(&self) -> &Arc<LyricsSessionController> {
        &self.lyrics
    }

    /// Listening analytics & history query service.
    pub fn stats(&self) -> &Arc<ListeningStatsService> {
        &self.stats
    }

    /// Sets host OS BCP-47 locale string used when `settings.language == LanguagePreference::System`.
    pub fn set_system_locale_hint(&self, locale: Option<String>) {
        *self.system_locale_hint.write() = locale;
    }

    /// Resolves effective UI locale from `settings.language` + system locale hint (`zh-CN` fallback).
    pub fn resolved_locale(&self) -> AppLocale {
        let lang = self.settings.snapshot().language;
        let hint = self.system_locale_hint.read();
        resolve_locale(lang, hint.as_deref(), AppLocale::ZhCn)
    }

    /// Creates a lightweight localized [`Translator`] bound to the active locale.
    pub fn translator(&self) -> Translator {
        Translator::new(self.resolved_locale())
    }

    /// Convenience helper translating an i18n message key in the active locale.
    pub fn t(&self, key: &str) -> String {
        self.translator().tr(key)
    }

    /// Mutates & persists `settings.json`, propagating live changes into playback and watcher roots.
    pub fn update_settings<F>(&self, mutate: F) -> CoreResult<AppSettings>
    where
        F: FnOnce(&mut AppSettings),
    {
        let next = self.settings.update(mutate)?;
        self.playback.apply_settings(&next);
        self.watcher.set_exclusions(next.library_exclusions.clone());
        if next.watch_library {
            let roots: Vec<PathBuf> = next
                .library_folders
                .iter()
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .collect();
            let _ = self.watcher.apply_roots(&roots);
        } else {
            let _ = self.watcher.apply_roots(&[]);
        }
        Ok(next)
    }

    /// Scans explicitly supplied directory roots synchronously.
    pub fn scan_directory(&self, roots: Vec<PathBuf>, mode: ScanMode) -> CoreResult<ScanSummary> {
        self.scanner.scan(&ScanOptions {
            roots,
            mode,
            cover_cache_dir: Some(self.paths.cover_cache_dir.clone()),
            reconcile_removals: true,
            legacy_userdata_dir: None,
        })
    }

    /// Scans all `settings.library_folders` synchronously (without repeating boot-time legacy sync).
    pub fn scan_configured_folders(&self, mode: ScanMode) -> CoreResult<ScanSummary> {
        let roots: Vec<PathBuf> = self
            .settings
            .snapshot()
            .library_folders
            .into_iter()
            .map(PathBuf::from)
            .collect();
        self.scan_directory(roots, mode)
    }

    /// Drains settled watcher changes from [`LibraryWatcherService`] and runs a targeted incremental
    /// scan over affected roots when non-empty.
    pub fn process_watcher_changes(&self) -> CoreResult<Option<ScanSummary>> {
        let changes = self.watcher.drain_settled_changes();
        if changes.is_empty() {
            return Ok(None);
        }
        let mut roots: Vec<PathBuf> = Vec::new();
        for ch in changes {
            if !roots.contains(&ch.root) {
                roots.push(ch.root);
            }
        }
        self.scan_directory(roots, ScanMode::Incremental).map(Some)
    }

    /// Runs incremental legacy sync against `legacy_dir` synchronously and caches the latest report.
    pub fn sync_legacy_userdata_now(&self, legacy_dir: &Path) -> CoreResult<LegacySyncReport> {
        let report = sync_from_legacy_userdata(&self.db, Some(legacy_dir))?;
        *self.last_legacy_sync.write() = Some(report.clone());
        Ok(report)
    }

    /// Returns the most recent legacy Electron incremental sync report, if any.
    pub fn last_legacy_sync_report(&self) -> Option<LegacySyncReport> {
        self.last_legacy_sync.read().clone()
    }

    /// Runs [`Self::scan_configured_folders`] on Tokio's blocking pool for async UI callers.
    pub async fn scan_configured_folders_async(
        self: &Arc<Self>,
        mode: ScanMode,
    ) -> CoreResult<ScanSummary> {
        let core = Arc::clone(self);
        tokio::task::spawn_blocking(move || core.scan_configured_folders(mode))
            .await
            .map_err(|e| crate::error::CoreError::Conflict(format!("scan task join failed: {e}")))?
    }

    /// Runs [`Self::sync_legacy_userdata_now`] on Tokio's blocking pool for async UI callers.
    pub async fn sync_legacy_userdata_async(
        self: &Arc<Self>,
        legacy_dir: PathBuf,
    ) -> CoreResult<LegacySyncReport> {
        let core = Arc::clone(self);
        tokio::task::spawn_blocking(move || core.sync_legacy_userdata_now(&legacy_dir))
            .await
            .map_err(|e| crate::error::CoreError::Conflict(format!("sync task join failed: {e}")))?
    }

    /// Builds current Command Palette action entries wired with live playback, lyrics, and translator state.
    pub fn command_palette_actions(&self) -> Vec<CommandPaletteAction> {
        let state = self.playback.snapshot();
        let settings = self.settings.snapshot();
        let current_track = state.window.as_ref().and_then(|w| w.current.as_ref());
        let title = current_track.and_then(|c| {
            c.track
                .as_ref()
                .map(|t| t.title.clone())
                .or_else(|| Some(c.track_id.clone()))
        });
        let queue_len = state.window.as_ref().map(|w| w.queue.total).unwrap_or(0);

        let ctx = CommandPaletteContext {
            has_current_track: current_track.is_some(),
            current_track_title: title,
            playing: state.clock.state == crate::playback::PlaybackTransportState::Playing,
            loading: state.clock.state == crate::playback::PlaybackTransportState::Loading,
            lyrics_visible: settings
                .desktop_lyrics
                .as_ref()
                .and_then(|v| v.get("enabled"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            queue_len,
            can_undo_queue: false,
            undo_label: None,
            translator: Some(self.translator()),
        };

        let pages: Vec<NavigationPageDefinition> = build_navigation_pages(&[]);
        CommandPaletteRegistry::build_actions(&ctx, &pages)
    }

    /// Flushes playback session, settings, and WAL checkpoint prior to application exit.
    pub fn shutdown(&self) -> CoreResult<()> {
        let settings = self.settings.snapshot();
        self.playback
            .save_playback_session(settings.playback_resume_mode)?;
        self.settings.save()?;
        let _ = self.db.checkpoint_wal(CheckpointMode::Truncate);
        Ok(())
    }
}
