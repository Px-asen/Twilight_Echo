//! Core playback coordinator: monotonic [`PlaybackSessionClock`], [`SleepTimerController`]
//! (scheduled pause, track-end, linear fade shutdown), `LibraryNativeQueueMaintainer` 2-slot
//! native queue feeder, full `tae` DSP/router/audition/analysis/visualization/AutoMix wiring,
//! and atomic `playback-session.json` & `queue-workspace.json` stores.

mod clock;
mod session;
mod sleep_timer;

pub use clock::{
    PlaybackClockIngestResult, PlaybackClockRejectReason, PlaybackClockSample,
    PlaybackClockSnapshot, PlaybackClockTransition, PlaybackSampleSource, PlaybackSessionClock,
    PlaybackTransportState,
};
pub use session::{
    LibraryPlaybackQueueReference, NamedQueueSession, PlaybackOrderEntry, PlaybackSessionDocument,
    PlaybackWorkspacePersistence, QueueWorkspaceDocument,
};
pub use sleep_timer::{
    SleepTimerAction, SleepTimerClockKind, SleepTimerController, SleepTimerMode, SleepTimerSchedule,
    SleepTimerState,
};

mod bookmarks_and_loops;
mod listening;
mod native_poll;
mod native_queue;
mod processing;
mod queue_binding;
mod queue_edits;
mod queue_order;
mod snapshot;
mod transport;

use native_queue::NativeBaseItems;
pub use native_queue::{build_tae_queue_item, entry_duration_seconds};

#[path = "discovery_station_queue.rs"]
mod discovery_station_queue;
#[path = "playing_volume.rs"]
mod playing_volume;
pub use playing_volume::MovieSongLease;
#[path = "queue_entry_actions.rs"]
mod queue_entry_actions;
pub use queue_entry_actions::QueueEntryAction;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, ReentrantMutex, RwLock};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tae::analysis::{AnalysisPoolConfig, AudioAnalysisPool, VisualizationLease, VisualizationTap};
use tae::automix::{AutoMixPipelineOutcome, TwilightAutoMixCoordinator};
use tae::dsp::{AuditionBranch, AuditionStatus, DspAuditionManager, DspOrchestrator};
use tae::router::{OutputRouteOutcome, OutputRouter};
use tae::types::{
    AudioProcessingSettings, AutoMixMode, DspGraphConfig, DspGraphStatus, OutputConfig,
    PlaybackInfo, PlaybackState, QueueItem as TaeQueueItem, ReplayGainTags as TaeReplayGainTags,
    VisualizationData, VisualizationOptions,
};
use tae::vst3::Vst3CatalogService;
use tae::{Engine, InputProvider};
use twilight_db::TwilightDb;
use twilight_db::identity::get_logical_track_key;
use twilight_db::pool::ReadVersion;
use twilight_db::queue::{
    LibraryNativeQueueMaintainer, LibraryQueueEdit, QueueEntryView, QueueInsertItem, QueueOrder,
    QueuePlayMode, QueuePlaybackWindow, clone_library_queue, create_library_queue,
    edit_library_queue, read_queue_page,
};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use uuid::Uuid;

use crate::analytics::{ListeningEventInput, ListeningStatsService};
use crate::error::{CoreError, CoreResult};
use crate::settings::{
    AppSettings, PlaybackOrderMode, PlaybackResumeMode, PreviousButtonAction, SleepTimerSettings,
};

#[path = "playback_ab_loop.rs"]
mod playback_ab_loop;
pub use playback_ab_loop::{AbLoopMode, AbLoopState};
#[path = "playback_automix.rs"]
mod playback_automix;
pub use playback_automix::AutoMixUiSnapshot;
pub(crate) use playback_automix::normalize_stem_mode;
#[path = "playback_bookmarks.rs"]
mod playback_bookmarks;
pub use playback_bookmarks::{
    BookmarkCommand, BookmarkSelection,
    BookmarkKind, BookmarksState, DEFAULT_LONG_TRACK_RESUME_SECONDS, MAX_BOOKMARK_LABEL_LENGTH,
    MAX_BOOKMARKS, MAX_BOOKMARKS_PER_TRACK, PlaybackBookmark, ResumeOffer,
};
#[path="playing_bpm.rs"]
mod playing_bpm;
#[path="playing_loudnorm.rs"] mod playing_loudnorm;
#[path = "queue_workspace.rs"]
mod workspace_service;
pub use workspace_service::{
    WorkspaceRestoreIssue, WorkspaceRestoreResult, WorkspaceRestoreSources,
};

/// Maximum named queue workspace sessions retained in `queue-workspace.json`.
pub const MAX_QUEUE_SESSIONS: usize = 20;
/// Maximum playback order history entries retained in `queue-workspace.json`.
pub const MAX_PLAYBACK_ORDER_ENTRIES: usize = 200;
/// Maximum JSON file size for playback session and workspace documents (`8 MiB`).
pub const MAX_PLAYBACK_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Threshold (seconds) after which Previous Track restarts the current track when
/// `PreviousButtonAction::Restart` is selected.
pub const PREVIOUS_RESTART_THRESHOLD_SECONDS: f64 = 3.0;

/// Source-owned stream pages differ in their handling of a decoder rejection.
#[derive(Clone, Copy)]
pub(crate) enum StreamPage { Radio, Podcast { rate: f64 } }

/// Snapshot of active queue & transport state exposed by [`PlaybackCoordinator`].
#[derive(Debug, Clone)]
pub struct PlaybackCoordinatorState {
    /// Current 2-slot active+next queue window.
    pub window: Option<QueuePlaybackWindow>,
    /// Active play mode.
    pub play_mode: PlaybackOrderMode,
    /// Current clock snapshot.
    pub clock: PlaybackClockSnapshot,
    /// Active software volume preference (`0.0..=volume_ceiling`).
    pub volume: f64,
    /// Effective hardware/temporary gain factor applied for sleep fades (`1.0` normal).
    pub sleep_fade_gain: f64,
    /// Active sleep timer state, if armed or fading.
    pub sleep_timer: Option<SleepTimerState>,
    /// Live stream ICY `StreamTitle` for the current active occurrence, if non-empty.
    pub stream_title: Option<String>,
}

struct SharedPlaybackSnapshot {
    source: Option<Arc<QueuePlaybackWindow>>,
    state: Arc<PlaybackCoordinatorState>,
}

impl SharedPlaybackSnapshot {
    fn matches(&self, source: &Option<Arc<QueuePlaybackWindow>>) -> bool {
        match (&self.source, source) {
            (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
            (None, None) => true,
            _ => false,
        }
    }
}

fn active_stream_title<'a>(
    window: &Option<QueuePlaybackWindow>,
    title: &'a Option<(String, String)>,
) -> Option<&'a str> {
    let current = window.as_ref()?.current.as_ref()?;
    let (id, title) = title.as_ref()?;
    (current.entry_id == *id).then_some(title.as_str())
}

/// Optional native `tae` subsystems bound into [`PlaybackCoordinator`].
pub struct NativeAudioStack {
    /// Shared native engine instance.
    pub engine: Arc<Engine>,
    /// Output device & hotplug router.
    pub router: Arc<OutputRouter>,
    /// Unified DSP graph orchestrator.
    pub dsp: Arc<DspOrchestrator>,
    /// Equal-loudness A/B audition controller.
    pub audition: Arc<DspAuditionManager>,
    /// Demand-counted spectrum/waveform visualization tap.
    pub vis_tap: Arc<VisualizationTap>,
    /// Multi-worker offline loudness/BPM analysis pool.
    pub analysis_pool: Arc<AudioAnalysisPool>,
    /// AutoMix AI transition coordinator.
    pub automix: Arc<TwilightAutoMixCoordinator>,
    /// Discovered/quarantined VST3 plugin catalog.
    pub vst3: Arc<Vst3CatalogService>,
}

fn default_vst3_helper_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
        dirs.push(dir.join("resources").join("audio-engine"));
        if let Some(parent) = dir.parent() {
            dirs.push(parent.join("resources").join("audio-engine"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("resources").join("audio-engine"));
    }
    dirs
}

impl NativeAudioStack {
    /// Initializes a live native audio stack backed by `engine` (`tae::Engine`).
    pub fn from_engine(engine: Arc<Engine>) -> Self {
        let router = Arc::new(OutputRouter::new((*engine).clone()));
        let vst3 = Arc::new(Vst3CatalogService::new(default_vst3_helper_search_dirs()));
        let dsp = Arc::new(DspOrchestrator::new((*engine).clone(), Arc::clone(&vst3)));
        let audition = Arc::new(DspAuditionManager::new(Arc::clone(&dsp), (*engine).clone()));
        let vis_tap = Arc::new(VisualizationTap::new((*engine).clone()));
        let analysis_pool = Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig::default()));
        let automix = Arc::new(TwilightAutoMixCoordinator::new(
            (*engine).clone(),
            Arc::clone(&analysis_pool),
            None,
        ));
        Self {
            engine,
            router,
            dsp,
            audition,
            vis_tap,
            analysis_pool,
            automix,
            vst3,
        }
    }
}

/// Top-level coordinator unifying `LibraryNativeQueueMaintainer`, `PlaybackSessionClock`,
/// `SleepTimerController`, `NativeAudioStack` (`tae`), and durable workspace/session storage.
pub struct PlaybackCoordinator {
    pub(crate) cast_route:playback_cast::Route,
    pub(crate) podcast_progress: OnceLock<Arc<crate::hub::podcast_progress::Observer>>,
    db: TwilightDb,
    bpm: playing_bpm::Observer,
    loudnorm: playing_loudnorm::Observer,
    automix: playback_automix::Observer,
    hotplug: Mutex<HotplugPollState>,
    last_engine_generation: AtomicU64,
    observed_native: Mutex<Option<NativePlaybackObservation>>,
    engine_events: Mutex<EngineEventInbox>,
    pub(crate) provider_slots:Arc<crate::hub::provider_audio::Slots>,
    native: OnceLock<NativeAudioStack>,
    input_provider:RwLock<Option<Arc<dyn InputProvider>>>,
    recovery:Mutex<AudioRecoveryState>,
    persistence: PlaybackWorkspacePersistence,
    maintainer: Mutex<Option<LibraryNativeQueueMaintainer>>,
    shared_snapshot: Mutex<Option<SharedPlaybackSnapshot>>,
    /// Set while a switch waits for its audio to open. See [`Self::opening_snapshot`].
    opening: Mutex<Option<PlaybackCoordinatorState>>,
    /// A rejected radio load stays selected for explicit retry, but cannot replace
    /// the last confirmed on-disk resume queue (CorePlaybackSession::uncertain).
    unconfirmed_radio_queue: Mutex<Option<String>>,
    play_mode: RwLock<PlaybackOrderMode>,
    clock: Mutex<PlaybackSessionClock>,
    sleep_timer: Mutex<SleepTimerController>,
    workspace_error: Mutex<Option<String>>,
    workspace_import_error: Mutex<Option<String>>,
    pending_history: Mutex<Vec<twilight_db::queue_workspace::HistoryEntry>>,
    last_played_entry: Mutex<Option<String>>,
    gain: Mutex<playing_volume::GainState>,
    settings_store: OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
    previous_action: RwLock<PreviousButtonAction>,
    resume_mode: RwLock<PlaybackResumeMode>,
    native_window: Mutex<Option<NativeWindowCursor>>,
    transport_serial: ReentrantMutex<()>,
    tone:Mutex<Option<output_edit::TestSession>>,
    route_warning:Mutex<Option<String>>,
    last_device_by_backend:Mutex<std::collections::BTreeMap<String,String>>,
    listening_tracker: Mutex<Option<ActiveListeningSession>>,
    ab_loop: Mutex<playback_ab_loop::AbLoopController>,
    bookmarks: playback_bookmarks::BookmarksService,
    dsp_assets: Mutex<tae::DspAssetLibrary>,
    last_scene_ctx_sig: Mutex<String>,
    stream_title: Mutex<Option<(String, String)>>,
}

#[derive(Debug, Clone)]
struct ActiveListeningSession {
    bookmark_key: playback_bookmarks::ListeningKey,
    bookmark_live: bool,
    entry_id: String,
    track_id: String,
    stat_key: String,
    title: String,
    artist: String,
    cover: Option<String>,
    cover_source: Option<String>,
    source: String,
    snapshot_json: Option<String>,
    duration_sec: f64,
    last_position_sec: f64,
    accumulated_seconds: f64,
    total_played_seconds: f64,
    last_playing_at_ms: Option<i64>,
    ever_played: bool,
    play_counted: bool,
}

#[derive(Default)]
struct EngineEventInbox {
    rx: Option<crossbeam_channel::Receiver<tae::EngineEvent>>,
    pending: std::collections::VecDeque<tae::EngineEvent>,
}

impl EngineEventInbox {
    fn from_rx(rx: Option<crossbeam_channel::Receiver<tae::EngineEvent>>) -> Self {
        Self {
            rx,
            pending: std::collections::VecDeque::new(),
        }
    }

    fn clear(&mut self) {
        self.pending.clear();
        if let Some(rx) = self.rx.as_ref() {
            while rx.try_recv().is_ok() {}
        }
    }

    fn set_rx(&mut self, rx: crossbeam_channel::Receiver<tae::EngineEvent>) {
        self.pending.clear();
        self.rx = Some(rx);
    }

    fn pop_next(&mut self) -> Option<tae::EngineEvent> {
        if let Some(ev) = self.pending.pop_front() {
            return Some(ev);
        }
        self.rx.as_ref().and_then(|rx| rx.try_recv().ok())
    }

    fn drain_stale_crash_events(&mut self, min_gen: u64) {
        let mut kept = std::collections::VecDeque::new();
        while let Some(ev) = self.pop_next() {
            if matches!(ev.name.as_str(), "host-crashed" | "host-fatal")
                && !crash_event_generation(&ev.payload_json).is_some_and(|g| g < min_gen)
            {
                kept.push_back(ev);
            }
        }
        self.pending = kept;
    }

    fn drain_has_crash(&mut self, min_gen: u64) -> bool {
        let mut crashed = false;
        while let Some(ev) = self.pop_next() {
            if matches!(ev.name.as_str(), "host-crashed" | "host-fatal")
                && !crash_event_generation(&ev.payload_json).is_some_and(|g| g < min_gen)
            {
                crashed = true;
            }
        }
        crashed
    }
}

fn crash_event_generation(payload_json: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(payload_json)
        .ok()
        .and_then(|v| v.get("generation").and_then(serde_json::Value::as_u64))
}

#[derive(Default)]
struct HotplugPollState {
    last_poll_at_ms: Option<i64>,
    last_diag_signature: String,
}

struct NativePlaybackObservation {
    generation: u64,
    entry_id: Option<String>,
    info: Arc<PlaybackInfo>,
}

struct NativeWindowCursor {
    items: Vec<TaeQueueItem>,
    base_items: NativeBaseItems,
    stream_kind: Option<NativeStreamKind>,
    revision: u64,
    track_serial: u64,
    queue_serial: u64,
    mode: String,
    failed: bool,
    terminal_boundary: bool,
    preferences_rev: (i64, i64, i64),
}

struct NativeStreamKind {
    window: Arc<QueuePlaybackWindow>,
    known_duration: bool,
    live: bool,
}

impl NativeStreamKind {
    fn is_live(cache: &mut Option<Self>, window: &Arc<QueuePlaybackWindow>, duration: f64) -> bool {
        // URL-only snapshots are live until the decoder reports a finite duration.
        let known_duration = duration.is_finite() && duration > 0.;
        if let Some(kind) = cache.as_ref()
            && Arc::ptr_eq(window, &kind.window) && kind.known_duration == known_duration
        {
            return kind.live;
        }
        let live = window.current.as_ref()
            .is_some_and(|e| playback_ab_loop::is_live_stream_entry(e, duration));
        *cache = Some(Self { window: Arc::clone(window), known_duration, live });
        live
    }
}

#[path="settings_restore_audio.rs"] mod settings_restore_audio;
#[path="playback_file_open.rs"]mod playback_file_open;
impl PlaybackCoordinator {
    fn restore_dsp(stack: &NativeAudioStack, settings: &AppSettings) -> CoreResult<()> {
        let pinned = settings
            .dsp_pinned_scene_id
            .as_deref()
            .and_then(|id| settings.dsp_scenes.iter().find(|v| v.id == id));
        stack.dsp.set_profile_for_initial_restore(settings.headphone_compensation.contribution());
        stack.dsp.set_scenes(settings.dsp_scenes.clone());
        stack.dsp.pin_scene(settings.dsp_pinned_scene_id.clone());
        stack.dsp.set_active_scene_id(pinned.map(|s| s.id.clone()));
        let processing = &settings.audio_processing;
        let stored = pinned.map(|s| &s.graph).or(settings.dsp_rack_graph.as_ref());
        if stored.is_some() || *processing != AudioProcessingSettings::default() {
            let mut graph = settings.headphone_compensation.manual_graph_on_restore(
                processing,
                stored.cloned().unwrap_or_else(|| stack.dsp.graph()),
            );
            // An EQ-free scene is intentional. Older standalone racks could save
            // the entire editable EQ in audioProcessing without a graph node.
            if pinned.is_none() && processing.eq_enabled {
                graph.ensure_equalizer(processing);
                if stored.is_none() {
                    graph.enabled = true;
                }
            }
            stack.dsp.apply_state(processing.clone(), graph, true)?;
        }
        Ok(())
    }
    /// Constructs a [`PlaybackCoordinator`], optionally wiring a live [`NativeAudioStack`].
    pub fn new(
        db: TwilightDb,
        native: Option<NativeAudioStack>,
        persistence: PlaybackWorkspacePersistence,
        settings: &AppSettings,
    ) -> CoreResult<Self> {
        let now = now_epoch_ms();
        let gain = playing_volume::GainState::new(settings);
        let route_warning = native.as_ref().and_then(|stack| {
            let locale = crate::i18n::resolve_locale(
                settings.language,
                None,
                crate::i18n::AppLocale::ZhCn,
            );
            output_edit::restore_for(stack, settings, locale)
                .err()
                .map(|e| e.to_string())
        });
        let automix = playback_automix::Observer::new(&persistence.session_path, settings);
        let vst3_dir = persistence.session_path.with_file_name("dsp-vst3");
        let (last_gen, engine_events) = if let Some(stack) = &native {
            let _ = stack.vst3.bind_storage_dir(&vst3_dir);
            Self::restore_dsp(stack, settings)?;
            // TAE starts at unity. A restored slider and ceiling must already
            // apply to the *decoder* before a queue is allowed to start.
            stack.router.set_desired_volume(gain.effective())?;
            automix.bind_stack(stack, settings);
            (
                stack.engine.generation(),
                Some(stack.engine.subscribe_events()),
            )
        } else {
            (0, None)
        };
        let workspace_error = workspace_service::import_native_workspace_for(
            &db,
            &persistence,
            crate::i18n::resolve_locale(settings.language, None, crate::i18n::AppLocale::ZhCn),
        )
        .err()
        .map(|e| e.to_string());
        let bookmarks = playback_bookmarks::BookmarksService::new(db.clone());
        let dsp_assets = tae::DspAssetLibrary::load(persistence.session_path.with_file_name("dsp-assets"))
            .unwrap_or_else(|_| {
                tae::DspAssetLibrary::load(std::env::temp_dir().join("twilight-dsp-assets"))
                    .expect("fallback dsp asset library")
            });
        if let Some(stack) = &native {
            for (id, path) in dsp_assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(Self {
            provider_slots:Arc::new(crate::hub::provider_audio::Slots::new(settings.ncm_playback_quality)),
            loudnorm: playing_loudnorm::Observer::new(persistence.session_path.with_file_name("loudness-analysis-cache.json")),
            bpm: playing_bpm::Observer::new(db.clone(),persistence.session_path.with_file_name("bpm-analysis-cache.json"),settings.auto_analyze_bpm),
            automix,
            hotplug: Mutex::new(HotplugPollState::default()),
            last_engine_generation: AtomicU64::new(last_gen),
            observed_native: Mutex::new(None),
            engine_events: Mutex::new(EngineEventInbox::from_rx(engine_events)),
            db,
            native: native.map(OnceLock::from).unwrap_or_default(),
            input_provider:RwLock::new(None),
            recovery:Mutex::new(AudioRecoveryState::default()),
            persistence,
            cast_route:Default::default(),
            podcast_progress: OnceLock::new(),
            maintainer: Mutex::new(None),
            shared_snapshot: Mutex::new(None),
            opening: Mutex::new(None),
            unconfirmed_radio_queue: Mutex::new(None),
            play_mode: RwLock::new(settings.play_mode),
            clock: Mutex::new(PlaybackSessionClock::new(now)),
            sleep_timer: Mutex::new(SleepTimerController::new()),
            workspace_error: Mutex::new(None),
            workspace_import_error: Mutex::new(workspace_error),
            pending_history: Mutex::new(Vec::new()),
            last_played_entry: Mutex::new(None),
            gain: Mutex::new(gain),
            settings_store: OnceLock::new(),
            previous_action: RwLock::new(settings.previous_button_action),
            resume_mode: RwLock::new(settings.playback_resume_mode),
            native_window: Mutex::new(None),
            transport_serial: ReentrantMutex::new(()),
            tone:Default::default(),
            route_warning:Mutex::new(route_warning),
            last_device_by_backend:Mutex::new(Default::default()),
            listening_tracker: Mutex::new(None),
            ab_loop: Mutex::new(playback_ab_loop::AbLoopController::default()),
            bookmarks,
            dsp_assets: Mutex::new(dsp_assets),
            last_scene_ctx_sig: Mutex::new(String::new()),
            stream_title: Mutex::new(None),
        })
    }

    /// Attaches a recovered engine to the existing application and SQLite queue.
    pub fn attach_native_engine(
        &self,
        engine: Arc<Engine>,
        settings: &AppSettings,
    ) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        if self.native.get().is_none() {
            let stack = NativeAudioStack::from_engine(engine);
            let _ = stack
                .vst3
                .bind_storage_dir(self.persistence.session_path.with_file_name("dsp-vst3"));
            if let Some(provider)=self.input_provider.read().clone(){stack.engine.set_input_provider(Some(provider))?;}
            let locale = self.resolved_locale();
            *self.route_warning.lock() = output_edit::restore_for(&stack, settings, locale)
                .err()
                .map(|e| e.to_string());
            for (id, path) in self.dsp_assets.lock().ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
            Self::restore_dsp(&stack, settings)?;
            let mut gain = *self.gain.lock();
            stack.router.set_desired_volume(gain.apply_settings(settings))?;
            let _ = self.native.set(stack);
            if let Some(bound) = self.native.get() {
                self.last_engine_generation
                    .store(bound.engine.generation(), Ordering::Release);
                self.engine_events
                    .lock()
                    .set_rx(bound.engine.subscribe_events());
                self.automix.bind_stack(bound, settings);
            }
        }
        self.apply_settings(settings);
        let state = self.snapshot();
        if let Some(window) = state.window {
            // Desktop retry may attach the engine after plugins are ready. Restoring a paused
            // historical ticket must not spend an audio grant before the user's next Play.
            if state.clock.state==PlaybackTransportState::Paused && (matches!(window.queue.source_kind.as_str(),"legacy"|"electron-active")||window.current.as_ref().is_some_and(crate::hub::provider_audio::legacy_ticket)){
                self.provider_slots.bind(&window);
                *self.native_window.lock()=None;
            }else{self.sync_native_window(&window, state.play_mode, false, state.clock.position)?;}
        }
        Ok(())
    }

    pub(crate) fn attach_settings(&self, store: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings_store.set(Arc::downgrade(store));
        self.bpm.attach_settings(store);
        self.loudnorm.attach_settings(store);
        self.provider_slots.attach_settings(store);
    }

    /// Apply live preferences without resetting the active queue's order.
    pub fn apply_settings(&self, settings: &AppSettings) {
        let _transport = self.transport_serial.lock();
        self.bpm.enable(settings.auto_analyze_bpm);
        *self.previous_action.write() = settings.previous_button_action;
        *self.resume_mode.write() = settings.playback_resume_mode;
        self.provider_slots.set_legacy_quality(settings.ncm_playback_quality);
        let effective = self.gain.lock().apply_settings(settings);
        if let Some(stack) = self.native.get() {
            let _ = stack.router.set_desired_volume(effective);
            if stack.dsp.sync_scenes(
                settings.dsp_scenes.clone(),
                settings.dsp_pinned_scene_id.clone(),
            ) {
                self.last_scene_ctx_sig.lock().clear();
            }
        }
        self.automix.apply_settings(settings, self.native.get());
    }

    /// Advances sleep timer & presentation clock on periodic UI/host tick (`~250ms–1s`).
    pub fn tick(&self, now_ms: i64) -> CoreResult<PlaybackCoordinatorState> {
        self.tick_with(now_ms, Self::snapshot)
    }

    /// Advances the same transport and observers as [`Self::tick`] without copying
    /// the hydrated queue on every desktop heartbeat.
    pub fn tick_shared(&self, now_ms: i64) -> CoreResult<Arc<PlaybackCoordinatorState>> {
        self.tick_with(now_ms, Self::shared_snapshot)
    }

    fn tick_with<T: From<PlaybackCoordinatorState>>(
        &self,
        now_ms: i64,
        snapshot: impl FnOnce(&Self) -> T,
    ) -> CoreResult<T> {
        self.flush_volume_preference(false)?;
        let _transport = self.transport_serial.lock();
        self.poll_native(now_ms)?;
        let (is_playing, soft_loop_seek) = {
            let mut clk = self.clock.lock();
            let _ = clk.estimate(now_ms);
            let snap = clk.snapshot();
            let playing = matches!(
                snap.state,
                PlaybackTransportState::Playing | PlaybackTransportState::Loading
            );
            let soft = if playing {
                let ab = self.ab_loop.lock();
                let st = ab.current();
                if st.mode == AbLoopMode::Soft {
                    st.a.zip(st.b)
                        .filter(|&(_, b)| clk.position_at(now_ms) + 0.02 >= b)
                        .map(|(a, _)| a)
                } else {
                    None
                }
            } else {
                None
            };
            (playing, soft)
        };
        if let Some(target_a) = soft_loop_seek {
            if self.is_managed_cast(){if let Some(rt)=self.cast_route.owner.get().and_then(std::sync::Weak::upgrade){rt.submit_managed_cast(crate::hub::CastTransportCommand::Seek(target_a),|_|{});}}
            else{let _ = self.seek_internal(target_a, false);}
        }
        self.flush_listening_progress(now_ms);
        let mut timer = self.sleep_timer.lock();
        let audible = is_playing
            && (!timer.state().is_some_and(|s| s.desktop_stop) || self.gain.lock().level > 0.);
        let act = timer.tick(now_ms, audible);
        drop(timer);
        match act {
            SleepTimerAction::StopNow => self.finish_desktop_stop(now_ms)?,
            SleepTimerAction::FadeGain(ratio) => {
                if let Err(e) = self.apply_sleep_fade_gain(ratio) {
                    if self
                        .sleep_timer
                        .lock()
                        .state()
                        .is_some_and(|s| s.desktop_stop)
                    {
                        self.finish_desktop_stop(now_ms)?;
                    }
                    return Err(e);
                }
            }
            SleepTimerAction::PauseNow => {
                self.apply_sleep_fade_gain(1.0)?;
                return self.pause().map(T::from);
            }
            SleepTimerAction::ArmWaitTrackEnd => {
                if let Some(stack) = self.native.get() {
                    let _ = stack.engine.set_pause_at_track_end(true);
                }
            }
            SleepTimerAction::None => {}
        }
        self.persist_fired_timer()?;
        Ok(snapshot(self))
    }

    /// Analysis received for the exact decoder source, including transient queue items.
    pub fn recording_bpm(&self,track_id:&str,path:&str)->Option<f64>{self.bpm.published(track_id,path)}
    pub fn bpm_cache_size(&self)->CoreResult<u64>{self.bpm.size()}
    pub fn clear_bpm_cache(&self)->CoreResult<()>{self.bpm.clear()}
    pub fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings_store
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    pub fn loudnorm_status(&self) -> &'static str {
        self.loudnorm.copy_for(self.resolved_locale())
    }
    pub fn loudnorm_waveform_peaks(&self, entry_id: &str) -> Option<String> {
        self.loudnorm.waveform_peaks_for_entry(entry_id)
    }
    pub fn loudness_cache_size(&self)->CoreResult<u64>{self.loudnorm.size()}
    pub fn clear_loudness_cache(&self)->CoreResult<()>{self.loudnorm.clear()}
    pub(crate) fn stop_bpm_observer(&self){self.bpm.shutdown()}
    pub(crate) fn stop_loudnorm_observer(&self){self.loudnorm.shutdown()}

    /// Exposes the attached [`NativeAudioStack`] when connected to `tae::Engine`.
    pub fn native(&self) -> Option<&NativeAudioStack> {
        self.native.get()
    }

    /// Registers or clears a custom `tae::InputProvider` on the connected `tae::Engine`.
    pub fn set_input_provider(&self, provider: Option<Arc<dyn InputProvider>>) -> CoreResult<()> {
        let _transport=self.transport_serial.lock();
        *self.input_provider.write()=provider.clone();
        if let Some(stack) = self.native.get() {
            stack.engine.set_input_provider(provider)?;
        }
        Ok(())
    }
    pub(crate) fn register_external_provider_queue(&self,owner:&str,id:Option<&str>){self.provider_slots.register_external_queue(owner,&self.db,id);}

    /// Exposes the underlying `AudioAnalysisPool` when `NativeAudioStack` is wired.
    pub fn analysis_pool(&self) -> Option<&Arc<AudioAnalysisPool>> {
        self.native.get().map(|n| &n.analysis_pool)
    }
}

impl Drop for PlaybackCoordinator {
    fn drop(&mut self) {
        self.stop_loudnorm_observer();
        self.stop_bpm_observer();
    }
}

pub(crate) fn to_queue_play_mode(mode: PlaybackOrderMode) -> QueuePlayMode {
    match mode {
        PlaybackOrderMode::Sequential | PlaybackOrderMode::Heart => QueuePlayMode::Sequential,
        PlaybackOrderMode::ListLoop => QueuePlayMode::Loop,
        PlaybackOrderMode::Repeat => QueuePlayMode::RepeatOne,
        PlaybackOrderMode::Shuffle => QueuePlayMode::Shuffle,
    }
}

fn to_native_play_mode_str(mode: PlaybackOrderMode) -> &'static str {
    match mode {
        PlaybackOrderMode::Repeat => "repeat",
        // SQL owns the full ordering. Looping a two-slot native window repeats stale tracks.
        PlaybackOrderMode::Sequential
        | PlaybackOrderMode::Heart
        | PlaybackOrderMode::ListLoop
        | PlaybackOrderMode::Shuffle => "sequential",
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[path="output_edit.rs"]
mod output_edit;
#[path="audio_recovery.rs"]
mod audio_recovery;
pub use audio_recovery::{AudioRecoveryKind,AudioRecoveryPhase,AudioRecoveryState};
#[path="output_profiles.rs"] pub mod output_profiles;
pub use output_edit::{OutputChoices,OutputChange};
#[path="output_parameters.rs"]
mod output_parameters;
pub use output_parameters::UpmixParameter;
pub(crate) use output_parameters::normalize_advanced_output;
pub(crate) fn profile_local_output(s:&AppSettings)->CoreResult<OutputConfig>{output_edit::native_config(s,None,None)}

#[path="playback_cast.rs"]
pub(crate) mod playback_cast;

#[cfg(test)]
mod automix_and_host_recovery_tests;
#[cfg(test)]
mod listening_stats_tests;
