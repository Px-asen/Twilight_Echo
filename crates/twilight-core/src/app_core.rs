//! Unified `AppCore` application orchestrator uniting `TwilightDb`, `SettingsStore`,
//! `LibraryScanner` + `%APPDATA%\TwilightEcho` legacy incremental sync, `LibraryWatcherService`,
//! `PlaybackCoordinator`, `NavigationController`, `LyricsSessionController`,
//! `ListeningStatsService`, and locale-reactive `Translator`.

#[path="electron_active_session.rs"]mod electron_active_session;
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
use crate::i18n::{AppLocale, Translator, pick};
use crate::navigation::{
    CommandPaletteAction, CommandPaletteContext, CommandPaletteRegistry, NavigationController,
    NavigationPageDefinition, build_navigation_pages_for,
};
use crate::playback::{NativeAudioStack, PlaybackCoordinator, PlaybackWorkspacePersistence};
use crate::scan_service::LibraryScanService;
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
    album_browser: Arc<twilight_db::album_browse::Browser>,
    settings: Arc<SettingsStore>,
    scanner: Arc<LibraryScanner>,
    watcher: Arc<LibraryWatcherService>,
    scan_service: LibraryScanService,
    playback: Arc<PlaybackCoordinator>,
    navigation: Arc<RwLock<NavigationController>>,
    lyrics: Arc<LyricsSessionController>,
    stats: Arc<ListeningStatsService>,
    system_locale_hint: RwLock<Option<String>>,
    last_legacy_sync: RwLock<Option<LegacySyncReport>>,
    last_legacy_sync_error: RwLock<Option<String>>,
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
        let fresh_active_profile=legacy_sync_on_boot && [&paths.settings_path,&paths.db_path,&paths.playback_session_path,&paths.queue_workspace_path].iter().all(|p|{
            let mut bak=p.as_os_str().to_owned();bak.push(".bak");!p.exists()&&!Path::new(&bak).exists()
        });
        let db = TwilightDb::open(&paths.db_path)?;
        twilight_db::library_removal::recover_claims(&db)?;
        let mut settings = Arc::new(SettingsStore::load_or_default(
            &paths.settings_path,
            &paths.cache_dir,
        )?);

        let persistence = PlaybackWorkspacePersistence::new(
            &paths.playback_session_path,
            &paths.queue_workspace_path,
        );
        // Existing native edits establish the local baseline before an Electron import.
        if let Err(error) = persistence.import_workspace(&db) {
            warn!(%error,"native queue workspace requires recovery");
        }

        let mut legacy_report = None;
        let mut legacy_error = None;
        let offline_source = twilight_db::legacy_offline::status(&db)?.map(|s| s.source_root);
        if legacy_sync_on_boot
            && let Some(legacy_dir) = paths.legacy_userdata_dir.as_ref().or(offline_source.as_ref())
            && (legacy_dir.exists() || offline_source.is_some())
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
                    legacy_error = Some(err.to_string());
                    warn!(error = %err, "legacy TwilightEcho incremental sync failed; continuing boot");
                }
            }
        }

        // Restore after any legacy synchronization, but before scanners, playback and file-backed
        // services open their state. A staged transaction may have added explicitly approved folders.
        let restored_native=crate::personal_backup::apply_on_startup(&paths.data_dir,&db)? == crate::personal_backup::Startup::Restored;
        if restored_native {
            settings=Arc::new(SettingsStore::load_or_default(&paths.settings_path,&paths.cache_dir)?);
        }
        twilight_db::personal::ensure_default_favorites_playlist(&db)?;
        // Older Electron profiles kept the preference in the eq-preferences domain.
        // The modern settings pair wins, including an explicit disabled preference.
        if settings.snapshot().audio_eq_auto_preamp.is_none() {
            use rusqlite::OptionalExtension as _;
            let old=db.read(|c| Ok(c.query_row("SELECT payload_json FROM app_kv_domains WHERE domain='eq-preferences'",[],|r|r.get::<_,String>(0)).optional()?))?;
            if let Some(v)=old.and_then(|row|serde_json::from_str::<serde_json::Value>(&row).ok())
                && v.get("autoPreamp").is_some(){
                let enabled=v["autoPreamp"]==true;
                let manual_db=v["manualPreamp"].as_f64().filter(|n|enabled&&(-24.0..=24.0).contains(n));
                settings.update(|s|s.audio_eq_auto_preamp=Some(crate::eq_settings::AutoPreamp{enabled,manual_db}))?;
            }
        }
        let current_settings = settings.snapshot();
        let boot_locale = crate::i18n::resolve_locale(
            current_settings.language,
            None,
            crate::i18n::AppLocale::ZhCn,
        );
        if fresh_active_profile && !restored_native && legacy_report.is_some() && let Some(root)=paths.legacy_userdata_dir.as_deref()
          && let Err(e)=electron_active_session::adopt_for(&db,root,&persistence,current_settings.playback_resume_mode,boot_locale){
            warn!(error=%e,"could not adopt original Electron active queue");legacy_error=Some(e.to_string());
        }

        let scanner = if let Some(ref eng) = engine {
            Arc::new(
                LibraryScanner::new(db.clone())
                    .with_sacd_probe(Arc::new(TaeSacdIsoProbe::new(Arc::clone(eng)))),
            )
        } else {
            Arc::new(LibraryScanner::new(db.clone()))
        };
        scanner.attach_settings(&settings);
        scanner
            .catalog_index
            .schedule_after_boot(&db, legacy_error.as_deref());

        let watcher = Arc::new(LibraryWatcherService::start(DEFAULT_WATCH_DEBOUNCE, None)?);
        let _ = watcher.scanner.set(Arc::downgrade(&scanner));
        watcher.set_exclusions(current_settings.library_exclusions.clone());
        if current_settings.watch_library {
            let roots: Vec<PathBuf> = current_settings
                .library_folders
                .iter()
                .map(PathBuf::from)
                .collect();
            if !roots.is_empty() {
                let _ = watcher.apply_roots(&roots);
            }
        }

        let native_stack = engine.map(NativeAudioStack::from_engine);
        let playback = Arc::new(PlaybackCoordinator::new(
            db.clone(),
            native_stack,
            persistence,
            &current_settings,
        )?);
        playback.attach_settings(&settings);
        if let Err(error) = playback.restore_playback_session(current_settings.playback_resume_mode) {
            warn!(%error, "could not restore playback session; continuing startup");
        }

        let lyrics = Arc::new(LyricsSessionController::load_or_default(
            db.clone(),
            &paths.lyrics_management_path,
        )?);
        lyrics.attach_settings(&settings);
        let stats = Arc::new(ListeningStatsService::new(db.clone()));
        stats.attach_settings(&settings);
        let navigation = Arc::new(RwLock::new(NavigationController::new()));
        let scan_service = LibraryScanService::start(
            scanner.clone(),
            watcher.clone(),
            settings.clone(),
            paths.cover_cache_dir.clone(),
        )?;

        Ok(Arc::new(Self {
            paths,
            album_browser: Arc::new(twilight_db::album_browse::Browser::new(db.clone())),
            db,
            settings,
            scanner,
            watcher,
            scan_service,
            playback,
            navigation,
            lyrics,
            stats,
            system_locale_hint: RwLock::new(None),
            last_legacy_sync: RwLock::new(legacy_report),
            last_legacy_sync_error: RwLock::new(legacy_error),
        }))
    }

    pub fn save_dsp_rack(
        &self,
        base: &tae::dsp::RackState,
        draft: tae::dsp::RackState,
    ) -> CoreResult<(tae::dsp::RackState, tae::types::DspGraphStatus)> {
        self.save_eq_rack(base,draft,None,None)
    }
    /// Scene selection and active scene edits publish only after the native graph is acknowledged.
    pub fn save_dsp_scene_rack(
        &self,
        base: &tae::dsp::RackState,
        draft: tae::dsp::RackState,
        expected_scenes: &[tae::DspScene],
        mut scenes: Vec<tae::DspScene>,
        expected_pin: Option<&str>,
        pinned: Option<String>,
    ) -> CoreResult<(tae::dsp::RackState, tae::types::DspGraphStatus)> {
        let locale = self.resolved_locale();
        let native = self.playback.native().ok_or_else(|| {
            crate::CoreError::NotFound(pick(locale, "音频引擎不可用", "Audio engine unavailable").into())
        })?;
        Ok(native.dsp.commit_scene_rack(base, draft, scenes.clone(), pinned.clone(), |applied| {
            if let Some(id)=&applied.scene_id && let Some(scene)=scenes.iter_mut().find(|s|&s.id==id) { scene.graph=applied.graph.clone(); }
            self.settings.try_update(|s| {
                if s.dsp_scenes != expected_scenes || s.dsp_pinned_scene_id.as_deref()!=expected_pin {
                    return Err(crate::CoreError::Conflict(pick(locale, "DSP 场景已在其他页面更改，请重新读取", "DSP scenes changed in another view; please reload").into()));
                }
                s.audio_processing=applied.processing.clone();s.dsp_rack_graph=Some(applied.graph.clone());
                s.dsp_scenes=scenes;s.dsp_pinned_scene_id=pinned;
                Ok(())
            }).map(|_|()).map_err(|e|tae::TaeError::EngineOperation(match locale { AppLocale::ZhCn => format!("保存场景失败：{e}"), AppLocale::EnUs => format!("Failed to save DSP scene: {e}") }))
        })?)
    }
    pub fn save_eq_rack(&self,base:&tae::dsp::RackState,draft:tae::dsp::RackState,auto:Option<crate::eq_settings::AutoPreamp>,headphones:Option<crate::eq_settings::HeadphoneCompensation>)->CoreResult<(tae::dsp::RackState,tae::types::DspGraphStatus)>{
        let locale = self.resolved_locale();
        let native = self
            .playback
            .native()
            .ok_or_else(|| crate::CoreError::NotFound(pick(locale, "音频引擎不可用", "Audio engine unavailable").into()))?;
        Ok(native.dsp.commit_rack_with_compensation(base, draft,headphones.as_ref().map(|p|p.contribution()), |applied| {
            self.settings
                .update(|s| {
                    if let Some(pref)=auto{s.audio_eq_auto_preamp=Some(pref);}
                    if let Some(correction)=headphones{s.headphone_compensation=correction;}
                    s.audio_processing = applied.processing.clone();
                    s.dsp_rack_graph = Some(applied.graph.clone());
                    if let Some(id) = &applied.scene_id
                        && let Some(scene) = s.dsp_scenes.iter_mut().find(|v| &v.id == id)
                    {
                        scene.graph = applied.graph.clone();
                    }
                })
                .map(|_| ())
                .map_err(|e| tae::TaeError::EngineOperation(match locale { AppLocale::ZhCn => format!("保存 DSP 设置失败：{e}"), AppLocale::EnUs => format!("Failed to save DSP settings: {e}") }))
        })?)
    }

    pub fn attach_native_engine(&self, engine: Arc<Engine>) -> CoreResult<()> {
        self.playback
            .attach_native_engine(engine.clone(), &self.settings.snapshot())?;
        self.scanner
            .attach_sacd_probe(Arc::new(TaeSacdIsoProbe::new(engine)));
        Ok(())
    }

    /// Headless transport uses memory PCM while retaining the saved desktop output preference.
    pub fn attach_headless_engine(&self, engine: Arc<Engine>) -> CoreResult<()> {
        let mut settings = self.settings.snapshot();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();
        settings.audio_exclusive_mode = false;
        settings.audio_output_config = tae::OutputConfig {
            output: settings.audio_output.clone(),
            device_id: settings.audio_device.clone(),
            ..Default::default()
        };
        self.playback.attach_native_engine(engine.clone(), &settings)?;
        if engine.playback_info()?.output_info.actual_backend != "bridge-pcm" {
            return Err(crate::CoreError::Conflict("Headless output did not acknowledge memory PCM".into()));
        }
        self.scanner.attach_sacd_probe(Arc::new(TaeSacdIsoProbe::new(engine)));
        Ok(())
    }

    pub fn recover_audio(&self,kind:crate::playback::AudioRecoveryKind,maintenance:impl FnOnce()->tae::TaeResult<()>)->CoreResult<()> {
        self.playback.recover_audio(&self.settings,kind,maintenance)?;
        if let Some(n)=self.playback.native(){self.scanner.attach_sacd_probe(Arc::new(TaeSacdIsoProbe::new(n.engine.clone())));}
        Ok(())
    }

    /// Returns resolved paths used by this instance.
    pub fn paths(&self) -> &AppCorePaths {
        &self.paths
    }

    /// Underlying SQLite database handle.
    pub fn album_browser(&self) -> &Arc<twilight_db::album_browse::Browser> {
        &self.album_browser
    }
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

    pub fn scan_service(&self) -> &LibraryScanService {
        &self.scan_service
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
        self.settings.set_system_locale_hint(locale.clone());
        *self.system_locale_hint.write() = locale;
    }

    /// Resolves effective UI locale from `settings.language` + system locale hint (`zh-CN` fallback).
    pub fn resolved_locale(&self) -> AppLocale {
        self.settings.resolved_locale()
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
        self.try_update_settings(|s|{mutate(s);Ok(())})
    }
    pub fn try_update_settings<F>(&self, mutate: F) -> CoreResult<AppSettings>
    where
        F: FnOnce(&mut AppSettings) -> CoreResult<()>,
    {
        let next = self.settings.try_update(mutate)?;
        self.playback.apply_settings(&next);
        self.watcher.set_exclusions(next.library_exclusions.clone());
        if next.watch_library {
            let roots: Vec<PathBuf> = next.library_folders.iter().map(PathBuf::from).collect();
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
        let report = match self.scanner.catalog_index.after_import(&self.db, || {
            sync_from_legacy_userdata(&self.db, Some(legacy_dir))
        }) {
            Ok(report) => report,
            Err(error) => {
                *self.last_legacy_sync_error.write() = Some(error.to_string());
                return Err(error.into());
            }
        };
        if report.found {
            *self.last_legacy_sync_error.write() = None;
        }
        *self.last_legacy_sync.write() = Some(report.clone());
        Ok(report)
    }

    pub fn catalog_index_status(&self) -> crate::catalog_index::CatalogIndexStatus {
        self.scanner.catalog_index.status()
    }

    pub fn complete_legacy_catalog_offline(&self) -> CoreResult<twilight_db::legacy_offline::OfflineCatalogReport> {
        let root = self.paths.legacy_userdata_dir.as_deref().ok_or_else(|| crate::CoreError::invalid_arg("未配置旧版曲库"))?;
        let mut result = None;
        self.scanner.catalog_index.after_import(&self.db, || {
            let completed = twilight_db::legacy_offline::complete(&self.db, root)?;
            let report = LegacySyncReport { found: true, root_dir: Some(completed.source_root.clone()), ..Default::default() };
            result = Some(completed);
            Ok(report)
        })?;
        *self.last_legacy_sync_error.write() = None;
        Ok(result.expect("successful offline completion returned a report"))
    }

    pub fn subscribe_catalog_index(
        &self,
    ) -> tokio::sync::watch::Receiver<crate::catalog_index::CatalogIndexStatus> {
        self.scanner.catalog_index.subscribe()
    }

    pub fn retry_catalog_index(&self) {
        self.scanner.catalog_index.retry_failed(&self.db);
    }

    /// Returns the most recent legacy Electron incremental sync report, if any.
    pub fn last_legacy_sync_report(&self) -> Option<LegacySyncReport> {
        self.last_legacy_sync.read().clone()
    }

    pub fn last_legacy_sync_error(&self) -> Option<String> {
        self.last_legacy_sync_error.read().clone()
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

        let pages: Vec<NavigationPageDefinition> =
            build_navigation_pages_for(self.resolved_locale(), &[]);
        CommandPaletteRegistry::build_actions(&ctx, &pages)
    }

    /// Verify fallible persistence before stopping services, so a failed exit can be retried.
    pub fn prepare_shutdown(&self) -> CoreResult<()> {
        self.playback.flush_resume_bookmark()?;
        self.playback.flush_workspace_history()?;
        self.playback.flush_volume_preference(true)?;
        let settings = self.settings.snapshot();
        self.playback
            .save_playback_session(settings.playback_resume_mode)?;
        self.settings.save()?;
        self.db.checkpoint_wal(CheckpointMode::Full)?;
        Ok(())
    }

    /// Flushes before stopping accepted library work and checkpointing the final writes.
    pub fn shutdown(&self) -> CoreResult<()> {
        self.prepare_shutdown()?;
        self.finish_shutdown();
        Ok(())
    }

    /// Stops workers after the caller has successfully prepared durable state.
    /// No fallible save follows service teardown: a rejected prepare leaves the runtime usable.
    pub(crate) fn finish_shutdown(&self) {
        self.playback.stop_bpm_observer();
        self.scan_service.shutdown();
        let _ = self.db.checkpoint_wal(CheckpointMode::Truncate);
    }
}
