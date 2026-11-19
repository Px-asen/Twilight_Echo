//! Full production Twilight Echo GPUI controller (`TwilightDesktopApp`),
//! integrating `TwilightRuntime` (`twilight-core`), all 18 `NavigationPageTarget` routes,
//! all 26 modal dialogs + `CommandPalette`, live audio/visualizer telemetry,
//! `twilight-win32` desktop integrations, secondary companion windows,
//! and the 32-scene `--screenshot-tour` state driver.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, Render, TitlebarOptions,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, div, px, size,
};
use tracing::{info, warn};
use twilight_core::tae::Engine;
use twilight_core::tae::analysis::VisualizationLease;
use twilight_core::tae::types::{
    AudioProcessingSettings, DspGraphConfig, EqBand as TaeEqBand, VisualizationOptions,
};
use twilight_core::twilight_db::library::{
    LibraryPagedReader, LibraryQuery, TrackRecord, get_track_by_id, query_window_snapshot,
};
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::{
    AppCorePaths, CommandPaletteContext, CoreRuntimeInfo, PlaybackOrderMode,
    PlaybackTransportState, ScanMode, TrackLyricsRequest, TwilightRuntime, TwilightRuntimeConfig,
};
use twilight_pages::dialogs::{DialogKind, DialogsAction, DialogsActions, DialogsHostView};
use twilight_pages::local_pages::{
    AlbumSummaryItem, ArtistProfileModel, LibraryDetailSection, LibraryTrackItem, LocalPageRoute,
    LocalPagesAction, LocalPagesActions, LocalPagesView, PlaylistCardItem, SongListDisplayMode,
};
use twilight_pages::playing_music::{
    LyricLineModel, LyricWordItem, PlayingMusicAction, PlayingMusicActions, PlayingMusicView,
};
use twilight_shell::hub_pages::{
    LoginAction, LoginActions, LoginPageModel, LoginPageView, NetworkProfileItem,
    NetworkSourcesAction, NetworkSourcesActions, NetworkSourcesPageModel, NetworkSourcesPageView,
    NetworkViewMode, PluginAction, PluginActions, PluginPageModel, PluginPageView,
    RadioPodcastAction, RadioPodcastActions, RadioPodcastPageModel, RadioPodcastPageView,
    RadioStationItem, RhineLabAction, RhineLabActions, RhineLabArchiveModel, RhineLabArchiveView,
    RhineTone, StreamingAction, StreamingActions, StreamingPageModel, StreamingPageView,
    StreamingTab, ZoneDeviceCard, ZoneKind, ZonesAction, ZonesActions, ZonesPageModel,
    ZonesPageView,
};
use twilight_shell::player_bar::PlayerBarMode;
use twilight_shell::title_bar::TitleBarTool;
use twilight_shell::view_model::{
    HifiStatusChip, HifiStatusTone, PageDockActionItem, PlayModeKind, QueueRowViewModel,
    ShellAction, ShellActions, ShellViewModel,
};
use twilight_shell::{AppShellView, ResolvedShellGeometry};
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{ThemeMode, ThemeTone};
use twilight_ui::ActiveThemeState;
use twilight_ui::workspaces::{
    AppearanceCameraPose, AppearancePageView, AppearancePartId, AppearanceWorkspaceActions,
    AppearanceWorkspaceModel, AppearanceWorkspaceTab, AudioWorkspaceTab, AudioWorkspaceView,
    DspNodeKind, DspNodeView, DspWorkspaceActions, DspWorkspaceModel, EqBandModel, EqMode,
    SettingsPageActions, SettingsPageModel, SettingsPageView, SettingsSectionKey,
    compute_composite_response, move_dsp_node,
};
use twilight_win32::hotkeys::{GlobalHotkeyManager, PlayerShortcutAction};
use twilight_win32::smtc::{SmtcButton, SmtcEvent, SmtcRepeatMode, SmtcUpdate, WindowsSmtcService};
use twilight_win32::taskbar::{TaskbarThumbbar, ThumbbarState};
use twilight_win32::tray::{SystemTrayHost, TrayEvent, TrayMenuState, TrayPlayMode};
use twilight_windows::common::{
    LogicalRect, MiniPlayerCommand, MiniPlayerPlayMode, MiniPlayerStateSnapshot, extract_win32_hwnd,
};
use twilight_windows::desktop_lyrics::{
    DesktopLyricsCallbacks, DesktopLyricsClockSnapshot, DesktopLyricsLine, DesktopLyricsSettingsV3,
    DesktopLyricsTransportAction, DesktopLyricsTransportState, DesktopLyricsWindow,
    DesktopLyricsWord,
};
use twilight_windows::dynamic_island::{
    DynamicIslandCallbacks, DynamicIslandConfig, DynamicIslandLyricLine, DynamicIslandWindow,
};
use twilight_windows::mini_player::{MiniPlayerCallbacks, MiniPlayerSettings, MiniPlayerWindow};

use crate::capture::{capture_hwnd_raw_to_png, extract_window_hwnd};
use crate::screenshot_tour::{
    EXTRA_TOUR_SCENES, TOUR_SCENES, TourCaptureTarget, TourSceneId, TourSceneSpec,
};
use crate::seed::{
    SeededStateBundle, TourCoverAssets, build_navigation_entries, build_palette_pages,
    build_seeded_state_bundle, compute_synthetic_visualizer, path_to_file_uri,
};

pub const MAIN_WINDOW_WIDTH_PX: f32 = 1495.0;
pub const MAIN_WINDOW_HEIGHT_PX: f32 = 883.0;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Shell(ShellAction),
    Local(LocalPagesAction),
    Playing(PlayingMusicAction),
    Dialogs(DialogsAction),
    Streaming(StreamingAction),
    Login(LoginAction),
    RadioPodcast(RadioPodcastAction),
    Network(NetworkSourcesAction),
    Zones(ZonesAction),
    Plugin(PluginAction),
    Rhine(RhineLabAction),
    MiniCommand(MiniPlayerCommand),
    LyricsTransport(DesktopLyricsTransportAction),
    DspSelectTab(AudioWorkspaceTab),
    DspToggleEnabled(bool),
    DspToggleEq(bool),
    DspSetEqMode(EqMode),
    DspSetEqPreamp(f64),
    DspSelectBand(usize),
    DspUpdateEqBand(usize, EqBandModel),
    DspApplyPreset(String),
    DspSelectNode(String),
    DspToggleNode(String, bool),
    DspMoveNode(usize, usize),
    DspAddNode(DspNodeKind),
    DspRemoveNode(String),
    DspSearchOpra(String),
    DspApplyOpra(String),
    DspApply,
    AppearanceTab(AppearanceWorkspaceTab),
    AppearanceTone(ThemeTone),
    AppearancePreset(String),
    AppearancePart(AppearancePartId),
    AppearanceDomain(twilight_ui::workspaces::ThemeStudioDomain),
    AppearanceCoverAccent(bool),
    AppearanceCamera(AppearanceCameraPose),
    AppearanceUndo,
    AppearanceRedo,
    AppearanceSave,
    SettingsSection(SettingsSectionKey),
    SettingsSearch(String),
    SettingsToggleBool(&'static str, bool),
    OpenDspTool,
    ShowDesktopLyrics(bool),
    ShowMiniPlayer(bool),
}

pub type SharedEventQueue = Arc<Mutex<Vec<AppEvent>>>;

fn push_event(queue: &SharedEventQueue, event: AppEvent) {
    if let Ok(mut guard) = queue.lock() {
        guard.push(event);
    }
}

/// Thread-safe snapshot of models rendered inside `AppShellView::content_renderer`.
struct RenderSharedState {
    event_queue: SharedEventQueue,
    active_page_id: String,
    active_tool: Option<TitleBarTool>,
    playing_page_open: bool,
    local_pages_entity: Entity<LocalPagesView>,
    playing_music_entity: Entity<PlayingMusicView>,
    streaming: StreamingPageModel,
    login: LoginPageModel,
    radio_podcast: RadioPodcastPageModel,
    network_sources: NetworkSourcesPageModel,
    zones: ZonesPageModel,
    plugins: PluginPageModel,
    rhine_archive: RhineLabArchiveModel,
    dsp_workspace: DspWorkspaceModel,
    appearance_workspace: AppearanceWorkspaceModel,
    settings_workspace: SettingsPageModel,
}

#[cfg(target_os = "windows")]
struct Win32DesktopHooks {
    smtc: WindowsSmtcService,
    tray: SystemTrayHost,
    hotkeys: GlobalHotkeyManager,
    thumbbar: Option<TaskbarThumbbar>,
    bound_hwnd_raw: Option<isize>,
}

#[cfg(target_os = "windows")]
impl Win32DesktopHooks {
    fn start(main_hwnd: Option<windows::Win32::Foundation::HWND>) -> Self {
        let _ = twilight_win32::app_identity::set_current_process_aumid(
            twilight_win32::app_identity::WINDOWS_APP_USER_MODEL_ID,
        );
        if let Some(hwnd) = main_hwnd {
            let _ = twilight_win32::app_identity::set_window_aumid(
                hwnd,
                twilight_win32::app_identity::WINDOWS_APP_USER_MODEL_ID,
            );
        }

        let smtc = WindowsSmtcService::with_default_identity();
        if let Err(err) = smtc.start(main_hwnd) {
            warn!("Win32 SMTC unavailable: {err}");
        }

        let tray = SystemTrayHost::new();
        if let Err(err) = tray.start(None, TrayMenuState::default()) {
            warn!("Win32 Tray unavailable: {err}");
        }

        let hotkeys = GlobalHotkeyManager::new();
        if let Err(err) = hotkeys.ensure_started() {
            warn!("Win32 GlobalHotkeys unavailable: {err}");
        }

        let thumbbar = TaskbarThumbbar::new(None)
            .map_err(|err| warn!("Win32 TaskbarThumbbar unavailable: {err}"))
            .ok();

        Self {
            smtc,
            tray,
            hotkeys,
            thumbbar,
            bound_hwnd_raw: main_hwnd.map(|h| h.0 as isize),
        }
    }
}

pub struct TourTempGuard(Option<PathBuf>);
impl Drop for TourTempGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Root desktop application view hosting `AppShellView`, all 18 routed pages,
/// all 26 modals, live `TwilightRuntime`, Win32 integrations, and companion windows.
pub struct TwilightDesktopApp {
    focus_handle: FocusHandle,
    shell: Entity<AppShellView>,
    local_pages: Entity<LocalPagesView>,
    playing_music: Entity<PlayingMusicView>,
    dialogs_host: Entity<DialogsHostView>,
    shared: Arc<Mutex<RenderSharedState>>,
    event_queue: SharedEventQueue,
    runtime: Option<Arc<TwilightRuntime>>,
    _vis_lease: Option<VisualizationLease>,
    active_track_index: usize,
    seed_bundle: SeededStateBundle,
    tour_covers: TourCoverAssets,
    _tour_temp_guard: TourTempGuard,
    is_tour_mode: bool,
    history_back: Vec<String>,
    history_forward: Vec<String>,
    muted_restore_volume: Option<f64>,
    theme_mode: ThemeMode,
    preset_id: BuiltInThemePresetId,
    mini_player_win: Option<WindowHandle<MiniPlayerWindow>>,
    desktop_lyrics_win: Option<WindowHandle<DesktopLyricsWindow>>,
    dynamic_island_win: Option<WindowHandle<DynamicIslandWindow>>,
    #[cfg(target_os = "windows")]
    win32: Option<Win32DesktopHooks>,
    last_tick: Instant,
    last_telemetry_poll: Instant,
}

impl Drop for TwilightDesktopApp {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(hooks) = self.win32.take() {
            hooks.smtc.stop();
            hooks.tray.stop();
        }
        if let Some(rt) = &self.runtime {
            let _ = rt.app().shutdown();
        }
    }
}

impl TwilightDesktopApp {
    /// Creates either interactive desktop mode (`tour_out_dir = None`) or deterministic
    /// 32-scene capture tour mode (`tour_out_dir = Some(...)`).
    pub fn new(tour_out_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_tour_mode(tour_out_dir, false, window, cx)
    }

    /// Creates desktop app with optional standard (32-scene) or extended (20-scene) capture tour.
    pub fn new_with_tour_mode(
        tour_out_dir: Option<PathBuf>,
        extra_tour: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        ActiveThemeState::init_global(cx);
        ActiveThemeState::update_global(cx, |theme| {
            theme.set_preset(BuiltInThemePresetId::TwilightEchoDefault);
            theme.set_mode(ThemeMode::Dark, true);
        });

        let is_tour_mode = tour_out_dir.is_some();
        let pid = std::process::id();
        let temp_tour_dir = is_tour_mode.then(|| {
            std::env::temp_dir().join(format!("twilight-gpui-tour-{pid}-{}", now_epoch_ms()))
        });

        let cover_dir = temp_tour_dir
            .as_ref()
            .map(|d| d.join("covers"))
            .unwrap_or_else(|| resolve_production_dirs().1.join("tour-covers"));
        let tour_covers = TourCoverAssets::generate_in(&cover_dir).unwrap_or_default();
        let mut bundle = build_seeded_state_bundle(&tour_covers);

        let mut runtime: Option<Arc<TwilightRuntime>> = None;
        let mut vis_lease: Option<VisualizationLease> = None;

        if !is_tour_mode {
            let (data_dir, cache_dir) = resolve_production_dirs();
            let paths = AppCorePaths::from_dirs(&data_dir, &cache_dir);
            let engine = match Engine::new() {
                Ok(eng) => {
                    info!("Loaded live twilight-audio-engine.dll");
                    Some(Arc::new(eng))
                }
                Err(err) => {
                    warn!(
                        "Audio engine unavailable ({err}); running in UI playback simulation mode"
                    );
                    None
                }
            };
            match TwilightRuntime::new(TwilightRuntimeConfig::new(paths, engine)) {
                Ok(rt) => {
                    vis_lease = rt.app().playback().acquire_visualization_lease().ok();
                    let live_tracks = load_initial_live_tracks(&rt);
                    if !live_tracks.is_empty() {
                        hydrate_bundle_from_live_runtime(&rt, &live_tracks, &mut bundle);
                    } else {
                        // Fresh interactive launch with no local library matches Electron's empty OnlineHome
                        bundle.local_pages.home_page_mode = twilight_core::HomePageMode::Auto;
                        bundle.local_pages.total_library_tracks = 0;
                        bundle.local_pages.tracks.clear();
                        bundle.local_pages.albums.clear();
                        bundle.local_pages.artists.clear();
                        bundle.local_pages.recent_tracks.clear();
                        bundle.local_pages.active_track_id = None;
                        bundle.shell_playback.track_id = None;
                        bundle.shell_playback.title.clear();
                        bundle.shell_playback.artist.clear();
                        bundle.shell_playback.album.clear();
                        bundle.shell_playback.cover_url = None;
                        bundle.shell_playback.position_sec = 0.0;
                        bundle.shell_playback.duration_sec = 0.0;
                        bundle.shell_playback.is_playing = false;
                        bundle.shell_queue.rows.clear();
                        bundle.shell_queue.total = 0;
                        bundle.shell_queue.current_index = None;
                        bundle.dialogs.tasks.clear();
                    }
                    let rt_bg = rt.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        if let Err(err) = rt_bg.initialize_async().await {
                            warn!("Async plugin/network bootstrap finished with warning: {err}");
                        }
                    })
                    .detach();
                    runtime = Some(rt);
                }
                Err(err) => {
                    warn!(
                        "TwilightRuntime initialization failed ({err}); falling back to seeded UI"
                    );
                }
            }
        }

        let event_queue: SharedEventQueue = Arc::new(Mutex::new(Vec::new()));

        let local_pages = {
            let q = event_queue.clone();
            let model = bundle.local_pages.clone();
            cx.new(|_| {
                LocalPagesView::new(
                    model,
                    LocalPagesActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Local(a.clone()));
                    }),
                )
            })
        };

        let playing_music = {
            let q = event_queue.clone();
            let model = bundle.playing_music.clone();
            cx.new(|_| {
                PlayingMusicView::new(
                    model,
                    PlayingMusicActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Playing(a.clone()));
                    }),
                )
            })
        };

        let dialogs_host = {
            let q = event_queue.clone();
            let model = bundle.dialogs.clone();
            let palette_pages = build_palette_pages();
            let palette_ctx = CommandPaletteContext::default();
            cx.new(|_| {
                DialogsHostView::new(
                    model,
                    DialogsActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Dialogs(a.clone()));
                    }),
                    palette_pages,
                    palette_ctx,
                )
            })
        };

        let shared = Arc::new(Mutex::new(RenderSharedState {
            event_queue: event_queue.clone(),
            active_page_id: "local-home".into(),
            active_tool: None,
            playing_page_open: false,
            local_pages_entity: local_pages.clone(),
            playing_music_entity: playing_music.clone(),
            streaming: bundle.streaming.clone(),
            login: bundle.login.clone(),
            radio_podcast: bundle.radio_podcast.clone(),
            network_sources: bundle.network_sources.clone(),
            zones: bundle.zones.clone(),
            plugins: bundle.plugins.clone(),
            rhine_archive: bundle.rhine_archive.clone(),
            dsp_workspace: bundle.dsp_workspace.clone(),
            appearance_workspace: bundle.appearance_workspace.clone(),
            settings_workspace: bundle.settings_workspace.clone(),
        }));

        let runtime_info = CoreRuntimeInfo::default();
        let mut shell_model = ShellViewModel::default();
        shell_model.window.width = MAIN_WINDOW_WIDTH_PX;
        shell_model.window.height = MAIN_WINDOW_HEIGHT_PX;
        shell_model.window.scroll_behind_caption = false;
        shell_model.menu_open = false;
        shell_model.active_page_id = "local-home".into();
        shell_model.active_route_title = "主页".into();
        shell_model.pages = build_navigation_entries();
        shell_model.expanded_groups = vec!["local".into(), "streaming".into(), "connect".into()];
        shell_model.playback = bundle.shell_playback.clone();
        shell_model.queue = bundle.shell_queue.clone();
        shell_model.hifi = bundle.shell_hifi.clone();

        let q_shell = event_queue.clone();
        let mut shell_view = AppShellView::with_model(
            &runtime_info,
            shell_model,
            ShellActions::with_handler(move |a| {
                push_event(&q_shell, AppEvent::Shell(a.clone()));
            }),
        );

        let shared_render = shared.clone();
        shell_view.set_content_renderer(Arc::new(move |shell_m, geom| {
            render_routed_page_content(&shared_render, shell_m, geom)
        }));

        let shell = cx.new(|_| shell_view);

        #[cfg(target_os = "windows")]
        let win32 = if !is_tour_mode {
            let hwnd = extract_window_hwnd(window);
            Some(Win32DesktopHooks::start(hwnd))
        } else {
            None
        };

        let initial_track_index = bundle.shell_queue.current_index.unwrap_or(0);
        let mut app = Self {
            focus_handle: cx.focus_handle(),
            shell,
            local_pages,
            playing_music,
            dialogs_host,
            shared,
            event_queue: event_queue.clone(),
            runtime,
            _vis_lease: vis_lease,
            active_track_index: initial_track_index,
            seed_bundle: bundle,
            tour_covers,
            _tour_temp_guard: TourTempGuard(temp_tour_dir),
            is_tour_mode,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            muted_restore_volume: None,
            theme_mode: ThemeMode::Dark,
            preset_id: BuiltInThemePresetId::TwilightEchoDefault,
            mini_player_win: None,
            desktop_lyrics_win: None,
            dynamic_island_win: None,
            #[cfg(target_os = "windows")]
            win32,
            last_tick: Instant::now(),
            last_telemetry_poll: Instant::now(),
        };

        app.sync_shell_chrome(cx);
        app.spawn_background_ticker(window, cx);
        if let Some(out_dir) = tour_out_dir {
            let scenes = if extra_tour {
                EXTRA_TOUR_SCENES
            } else {
                TOUR_SCENES
            };
            app.spawn_screenshot_tour(out_dir, scenes, window, cx);
        } else {
            window.focus(&app.focus_handle, cx);
        }
        app
    }

    fn spawn_background_ticker(&self, window: &mut Window, cx: &mut Context<Self>) {
        let eq = self.event_queue.clone();
        cx.spawn_in(window, async move |weak_app, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let events: Vec<AppEvent> = eq
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();

                let keep_going = weak_app
                    .update_in(cx, |app, win, cx| {
                        for ev in events {
                            app.dispatch_app_event(ev, win, cx);
                        }
                        app.tick_live_state(win, cx);
                        cx.notify();
                    })
                    .is_ok();

                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn spawn_screenshot_tour(
        &self,
        out_dir: PathBuf,
        scenes: &'static [TourSceneSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak_app, cx| {
            // Allow initial window layout & DX11 surface creation to settle cleanly.
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;

            if let Err(err) = fs::create_dir_all(&out_dir) {
                tracing::error!(
                    "Failed to create tour output dir {}: {err}",
                    out_dir.display()
                );
                let _ = cx.update(|_, app| app.quit());
                return;
            }

            let mut failures = Vec::new();

            for (idx, spec) in scenes.iter().enumerate() {
                let applied = weak_app.update_in(cx, |app, win, cx| {
                    app.apply_tour_scene(spec.id, win, cx);
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }

                // Two-pass settle: frame 1 spawns GPUI asset/image decodes & GPU uploads,
                // second notify + wait guarantees decoded textures & DX11 surfaces paint before capture.
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let _ = weak_app.update_in(cx, |app, _win, cx| {
                    app.sync_secondary_windows(cx);
                    cx.notify();
                });
                let settle_ms = match spec.target {
                    TourCaptureTarget::MainWindow => 180,
                    TourCaptureTarget::DynamicIslandWindow => 620,
                    _ => 240,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(settle_ms))
                    .await;

                let out_path = out_dir.join(spec.filename);
                let hwnd_res = weak_app.update_in(cx, |app, win, cx| {
                    app.resolve_tour_target_hwnd_raw(spec.target, win, cx)
                });
                match hwnd_res {
                    Ok(Ok(hwnd_raw)) => {
                        let out_clone = out_path.clone();
                        let cap_res = cx
                            .background_executor()
                            .spawn(async move { capture_hwnd_raw_to_png(hwnd_raw, &out_clone) })
                            .await;
                        match cap_res {
                            Ok(stats) => {
                                info!(
                                    scene = idx + 1,
                                    file = spec.filename,
                                    width = stats.width,
                                    height = stats.height,
                                    non_black = stats.non_black_pixels,
                                    alpha_upgraded = stats.alpha_upgraded,
                                    "Captured tour scene"
                                );
                            }
                            Err(err) => {
                                tracing::error!("Capture error on {}: {err}", spec.filename);
                                failures.push(format!("{}: {err}", spec.filename));
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::error!("Capture HWND error on {}: {err}", spec.filename);
                        failures.push(format!("{}: {err}", spec.filename));
                    }
                    Err(err) => {
                        failures.push(format!("{}: update error {err}", spec.filename));
                        break;
                    }
                }
            }

            let _ = weak_app.update_in(cx, |app, _win, cx| {
                app.close_all_companion_windows(cx);
            });
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;

            if !failures.is_empty() {
                tracing::error!("Screenshot tour completed with failures: {:?}", failures);
            } else {
                info!(
                    count = scenes.len(),
                    dir = %out_dir.display(),
                    "Screenshot tour completed 100% cleanly"
                );
            }

            let _ = cx.update(|_, app| {
                app.quit();
            });
        })
        .detach();
    }

    #[allow(unused_variables)]
    fn resolve_tour_target_hwnd_raw(
        &self,
        target: TourCaptureTarget,
        main_window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<isize> {
        #[cfg(target_os = "windows")]
        {
            let hwnd = match target {
                TourCaptureTarget::MainWindow => extract_window_hwnd(main_window)
                    .ok_or_else(|| anyhow::anyhow!("missing main window HWND"))?,
                TourCaptureTarget::MiniPlayerWindow => {
                    let handle = self
                        .mini_player_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("MiniPlayer window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("MiniPlayer HWND unavailable"))?
                }
                TourCaptureTarget::DesktopLyricsWindow => {
                    let handle = self
                        .desktop_lyrics_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("DesktopLyrics window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("DesktopLyrics HWND unavailable"))?
                }
                TourCaptureTarget::DynamicIslandWindow => {
                    let handle = self
                        .dynamic_island_win
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("DynamicIsland window not open"))?;
                    handle
                        .update(cx, |_, win, _| extract_win32_hwnd(win))
                        .ok()
                        .flatten()
                        .ok_or_else(|| anyhow::anyhow!("DynamicIsland HWND unavailable"))?
                }
            };
            Ok(hwnd.0 as isize)
        }
        #[cfg(not(target_os = "windows"))]
        {
            anyhow::bail!("tour capture requires Windows HWND");
        }
    }

    /// Configures the deterministic visual state for a single tour scene.
    pub fn apply_tour_scene(
        &mut self,
        scene: TourSceneId,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            scene,
            TourSceneId::MiniPlayer | TourSceneId::DesktopLyrics | TourSceneId::DynamicIsland
        ) {
            self.close_all_companion_windows(cx);
        }

        // Reset overlays / drawers cleanly between scenes.
        self.dialogs_host.update(cx, |dh, _| {
            dh.model.active_dialog = None;
            dh.model.task_center_open = false;
            dh.model.experience_flyout_open = false;
            dh.model.tasks = self.seed_bundle.dialogs.tasks.clone();
        });
        if scene != TourSceneId::EmptyHome {
            self.local_pages.update(cx, |lp, _| {
                lp.model.home_page_mode = twilight_core::HomePageMode::Local;
                lp.model.tracks = self.seed_bundle.local_pages.tracks.clone();
                lp.model.albums = self.seed_bundle.local_pages.albums.clone();
                lp.model.artists = self.seed_bundle.local_pages.artists.clone();
                lp.model.recent_tracks = self.seed_bundle.local_pages.recent_tracks.clone();
                lp.model.total_library_tracks = self.seed_bundle.local_pages.total_library_tracks;
                lp.model.active_track_id = self.seed_bundle.local_pages.active_track_id.clone();
                lp.model.search_query.clear();
            });
            self.shell.update(cx, |sh, _| {
                sh.model.playback = self.seed_bundle.shell_playback.clone();
            });
        }
        self.shell.update(cx, |sh, _| {
            sh.model.queue.open = false;
            sh.model.hifi.open = false;
            sh.model.volume_drawer_open = false;
            sh.model.notifications_open = false;
            sh.model.window.immersive = false;
            sh.model.window.has_player_bar = true;
            sh.model.active_tool = None;
            sh.model.player_bar_mode = PlayerBarMode::Standard;
        });
        self.set_playing_page_open(false, cx);

        let mut theme_mode = ThemeMode::Dark;
        let mut preset = BuiltInThemePresetId::TwilightEchoDefault;
        let mut menu_open = false;

        match scene {
            TourSceneId::HomeDark => {
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::HomeLight => {
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::HomeSidebarOpen => {
                menu_open = true;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::SongListTable => {
                self.navigate_to_page("allSongs", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                });
            }
            TourSceneId::AlbumsGrid => {
                self.navigate_to_page("albums", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::AlbumGrid;
                });
            }
            TourSceneId::Artists => {
                self.navigate_to_page("artists", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::ArtistGrid;
                });
            }
            TourSceneId::PlayingMusicLyrics => {
                self.set_playing_page_open(true, cx);
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.position_sec = 7.0;
                    m.visualizer_open = false;
                    m.customizer_open = false;
                    m.mv_enabled = false;
                    pm.update_model(m, true);
                });
            }
            TourSceneId::HifiDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = true;
                });
            }
            TourSceneId::QueueDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = true;
                });
            }
            TourSceneId::DspRack => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::DspRack;
                }
            }
            TourSceneId::Equalizer => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                    guard.dsp_workspace.eq_mode = EqMode::Graphic;
                }
            }
            TourSceneId::AppearanceAdjust => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Adjust;
                    guard.appearance_workspace.active_part = AppearancePartId::Overview;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::ThemeStudio => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                    guard.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::ThemeWorkshop => {
                if let Ok(mut guard) = self.shared.lock() {
                    guard.appearance_workspace.active_tab = AppearanceWorkspaceTab::Workshop;
                    guard.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    guard.appearance_workspace.camera.restore_2d();
                }
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
            }
            TourSceneId::Settings => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
            }
            TourSceneId::Plugins => {
                self.navigate_to_page("plugins", cx);
                self.set_active_tool(Some(TitleBarTool::Plugins), cx);
            }
            TourSceneId::StreamingHome => {
                self.navigate_to_page("streaming-home", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.streaming.active_tab = StreamingTab::Home;
                }
            }
            TourSceneId::NetworkSources => {
                self.navigate_to_page("network", cx);
            }
            TourSceneId::RadioPodcast => {
                self.navigate_to_page("radio", cx);
            }
            TourSceneId::Zones => {
                self.navigate_to_page("zones", cx);
                self.set_active_tool(Some(TitleBarTool::Zones), cx);
            }
            TourSceneId::Analytics => {
                self.navigate_to_page("analytics", cx);
            }
            TourSceneId::PresetAurora => {
                preset = BuiltInThemePresetId::AuroraReference;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetObsidian => {
                preset = BuiltInThemePresetId::ObsidianGlass;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetPaper => {
                preset = BuiltInThemePresetId::PaperLight;
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetNeon => {
                preset = BuiltInThemePresetId::NeonGradient;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetStudio => {
                preset = BuiltInThemePresetId::StudioSplit;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::PresetZen => {
                preset = BuiltInThemePresetId::ZenMinimal;
                theme_mode = ThemeMode::Light;
                self.navigate_to_page("local-home", cx);
            }
            TourSceneId::CommandPalette => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::CommandPalette);
                    dh.model.command_query = String::new();
                });
            }
            TourSceneId::ImportDialog => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::Import);
                });
            }
            TourSceneId::MiniPlayer => {
                self.navigate_to_page("local-home", cx);
                self.open_or_focus_mini_player(cx);
            }
            TourSceneId::DesktopLyrics => {
                self.close_mini_player(cx);
                self.open_or_focus_desktop_lyrics(cx);
            }
            TourSceneId::DynamicIsland => {
                self.close_desktop_lyrics(cx);
                self.open_or_focus_dynamic_island(cx);
            }
            TourSceneId::EmptyHome => {
                self.navigate_to_page("local-home", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.home_page_mode = twilight_core::HomePageMode::Auto;
                    lp.model.total_library_tracks = 0;
                    lp.model.tracks.clear();
                    lp.model.albums.clear();
                    lp.model.artists.clear();
                    lp.model.active_track_id = None;
                });
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.track_id = None;
                    sh.model.playback.title.clear();
                    sh.model.playback.artist.clear();
                    sh.model.playback.cover_url = None;
                    sh.model.playback.position_sec = 0.0;
                    sh.model.playback.duration_sec = 0.0;
                });
            }
            TourSceneId::Playlists => {
                self.navigate_to_page("playlists", cx);
            }
            TourSceneId::Folders => {
                self.navigate_to_page("folders", cx);
            }
            TourSceneId::Genres => {
                self.navigate_to_page("genres", cx);
            }
            TourSceneId::Recent => {
                self.navigate_to_page("recent", cx);
                self.local_pages.update(cx, |lp, _| {
                    lp.model.recent_tracks.clear();
                });
            }
            TourSceneId::Search => {
                self.navigate_to_page("search", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.streaming.search_query.clear();
                }
            }
            TourSceneId::Discover => {
                self.navigate_to_page("discover", cx);
            }
            TourSceneId::MyLibrary => {
                self.navigate_to_page("library", cx);
            }
            TourSceneId::Cloud => {
                self.navigate_to_page("cloud", cx);
            }
            TourSceneId::VolumeDrawer => {
                self.navigate_to_page("local-home", cx);
                self.shell.update(cx, |sh, _| {
                    sh.model.volume_drawer_open = true;
                });
            }
            TourSceneId::TaskCenter => {
                self.navigate_to_page("local-home", cx);
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.tasks.clear();
                    dh.model.task_center_open = true;
                });
                self.shell.update(cx, |sh, _| {
                    sh.model.notifications_open = true;
                });
            }
            TourSceneId::LoginDialog => {
                self.navigate_to_page("login", cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.login.disclaimer_accepted = false;
                    guard.login.selected_provider_id = Some("ncm-provider".into());
                }
            }
            TourSceneId::DspOverview => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Overview;
                }
            }
            TourSceneId::EqParametric => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                    guard.dsp_workspace.eq_mode = EqMode::Parametric;
                }
            }
            TourSceneId::DspOutput => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Output;
                }
            }
            TourSceneId::DspLibrary => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.dsp_workspace.active_tab = AudioWorkspaceTab::Library;
                }
            }
            TourSceneId::SettingsGeneral => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::General;
                }
            }
            TourSceneId::SettingsAppearance => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Appearance;
                }
            }
            TourSceneId::SettingsPlayback => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Playback;
                }
            }
            TourSceneId::SettingsLyrics => {
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut guard) = self.shared.lock() {
                    guard.settings_workspace.active_section = SettingsSectionKey::Lyrics;
                }
            }
        }

        self.apply_theme_and_menu(preset, theme_mode, menu_open, cx);
        self.sync_shell_chrome(cx);
    }

    fn sync_shell_chrome(&mut self, cx: &mut Context<Self>) {
        let (active_page_id, active_tool, playing_open, app_tab, app_tone, exploded_3d) = self
            .shared
            .lock()
            .map(|g| {
                (
                    g.active_page_id.clone(),
                    g.active_tool,
                    g.playing_page_open,
                    g.appearance_workspace.active_tab,
                    g.appearance_workspace.tone,
                    g.appearance_workspace.camera.exploded_3d,
                )
            })
            .unwrap_or((
                String::new(),
                None,
                false,
                AppearanceWorkspaceTab::Adjust,
                ThemeTone::Dark,
                false,
            ));

        let is_login = active_page_id == "login" && active_tool.is_none();
        let hide_player_bar = is_login
            || matches!(
                active_tool,
                Some(
                    TitleBarTool::Dsp
                        | TitleBarTool::Appearance
                        | TitleBarTool::Settings
                        | TitleBarTool::Plugins
                )
            )
            || self.preset_id == BuiltInThemePresetId::PaperLight;

        let bar_mode = match self.preset_id {
            BuiltInThemePresetId::AuroraReference | BuiltInThemePresetId::ObsidianGlass => {
                PlayerBarMode::Compact
            }
            _ => PlayerBarMode::Standard,
        };

        let center_pills = if active_tool == Some(TitleBarTool::Appearance) {
            let tone_pill = PageDockActionItem {
                id: "toggle-preview-tone".into(),
                title: if app_tone == ThemeTone::PureWhite {
                    "○ 浅色预览".into()
                } else {
                    "◐ 深色预览".into()
                },
                active: false,
            };
            let d3_pill = PageDockActionItem {
                id: "toggle-3d-preview".into(),
                title: "◇ 3D 预览".into(),
                active: exploded_3d,
            };
            match app_tab {
                AppearanceWorkspaceTab::Adjust => vec![
                    tone_pill,
                    d3_pill,
                    PageDockActionItem {
                        id: "reset-preview".into(),
                        title: "↺ 重置预览".into(),
                        active: false,
                    },
                ],
                AppearanceWorkspaceTab::Studio | AppearanceWorkspaceTab::Workshop => vec![
                    tone_pill,
                    d3_pill,
                    PageDockActionItem {
                        id: "theme-undo".into(),
                        title: "← 撤销主题".into(),
                        active: false,
                    },
                    PageDockActionItem {
                        id: "theme-redo".into(),
                        title: "→ 重做主题".into(),
                        active: false,
                    },
                    PageDockActionItem {
                        id: "theme-apply".into(),
                        title: "✓ 应用主题".into(),
                        active: true,
                    },
                ],
            }
        } else {
            Vec::new()
        };

        let can_back = playing_open
            || is_login
            || matches!(
                active_tool,
                Some(
                    TitleBarTool::Dsp
                        | TitleBarTool::Appearance
                        | TitleBarTool::Settings
                        | TitleBarTool::Plugins
                )
            )
            || !self.history_back.is_empty();
        let can_fwd = !self.history_forward.is_empty();

        self.shell.update(cx, |sh, _| {
            sh.model.window.has_player_bar = !hide_player_bar;
            sh.model.player_bar_mode = bar_mode;
            sh.model.can_go_back = can_back;
            sh.model.can_go_forward = can_fwd;
            sh.model.title_center_pills = center_pills;
        });
    }

    fn apply_theme_and_menu(
        &mut self,
        preset: BuiltInThemePresetId,
        mode: ThemeMode,
        menu_open: bool,
        cx: &mut Context<Self>,
    ) {
        self.preset_id = preset;
        self.theme_mode = mode;
        ActiveThemeState::update_global(cx, |theme| {
            theme.set_preset(preset);
            theme.set_mode(mode, mode != ThemeMode::Light);
        });
        self.shell.update(cx, |sh, _| {
            sh.model.preset_id = preset;
            sh.model.theme_mode = mode;
            sh.model.menu_open = menu_open;
        });
        self.local_pages.update(cx, |lp, _| {
            lp.model.preset_id = preset;
            lp.model.theme_mode = mode;
        });
        self.playing_music.update(cx, |pm, _| {
            pm.model.theme_mode = mode;
        });
        if let Ok(mut guard) = self.shared.lock() {
            guard.appearance_workspace.selected_preset_id = preset.as_str().into();
            guard.appearance_workspace.tone = match mode {
                ThemeMode::Light => ThemeTone::PureWhite,
                _ => ThemeTone::Dark,
            };
        }
        self.sync_shell_chrome(cx);
    }

    fn navigate_to_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.active_page_id = page_id.into();
            guard.active_tool = None;
            guard.playing_page_open = false;
            match page_id {
                "streaming-home" => guard.streaming.active_tab = StreamingTab::Home,
                "discover" => guard.streaming.active_tab = StreamingTab::Discover,
                "library" => guard.streaming.active_tab = StreamingTab::Library,
                "cloud" => guard.streaming.active_tab = StreamingTab::Cloud,
                "search" => guard.streaming.active_tab = StreamingTab::Search,
                _ => {}
            }
        }
        self.local_pages.update(cx, |lp, _| match page_id {
            "local-home" | "home" => lp.model.route = LocalPageRoute::Home,
            "allSongs" => {
                lp.model.route = LocalPageRoute::SongList;
                lp.model.song_display_mode = SongListDisplayMode::Table;
                lp.model.detail_section = LibraryDetailSection::Tracks;
            }
            "albums" => {
                lp.model.route = LocalPageRoute::SongList;
                lp.model.song_display_mode = SongListDisplayMode::AlbumGrid;
                lp.model.detail_section = LibraryDetailSection::Tracks;
            }
            "artists" => {
                lp.model.route = LocalPageRoute::SongList;
                lp.model.song_display_mode = SongListDisplayMode::ArtistGrid;
                lp.model.detail_section = LibraryDetailSection::Tracks;
            }
            "folders" => {
                lp.model.route = LocalPageRoute::SongList;
                lp.model.song_display_mode = SongListDisplayMode::FolderGrid;
                lp.model.detail_section = LibraryDetailSection::Tracks;
            }
            "genres" => {
                lp.model.route = LocalPageRoute::SongList;
                lp.model.detail_section = LibraryDetailSection::GenreBrowse;
            }
            "playlists" => lp.model.route = LocalPageRoute::Playlists,
            "recent" => lp.model.route = LocalPageRoute::RecentPlayback,
            "analytics" => lp.model.route = LocalPageRoute::ListeningAnalytics,
            _ => {}
        });
        let title = page_title_for_id(page_id);
        self.shell.update(cx, |sh, _| {
            sh.model.active_page_id = page_id.into();
            sh.model.active_tool = None;
            sh.model.active_route_title = title.into();
            sh.model.window.immersive = false;
        });
        self.sync_shell_chrome(cx);
    }

    fn set_active_tool(&mut self, tool: Option<TitleBarTool>, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.active_tool = tool;
            guard.playing_page_open = false;
        }
        self.shell.update(cx, |sh, _| {
            sh.model.active_tool = tool;
            sh.model.window.immersive = false;
        });
        self.sync_shell_chrome(cx);
    }

    fn set_playing_page_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.playing_page_open = open;
            if open {
                guard.active_tool = None;
            }
        }
        self.shell.update(cx, |sh, _| {
            sh.model.window.immersive = open;
            if open {
                sh.model.active_tool = None;
            }
        });
        self.sync_shell_chrome(cx);
    }

    fn dispatch_app_event(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::Shell(action) => self.handle_shell_action(action, window, cx),
            AppEvent::Local(action) => self.handle_local_action(action, cx),
            AppEvent::Playing(action) => self.handle_playing_action(action, cx),
            AppEvent::Dialogs(action) => self.handle_dialog_action(action, cx),
            AppEvent::Streaming(action) => self.handle_streaming_action(action, cx),
            AppEvent::Login(action) => self.handle_login_action(action, cx),
            AppEvent::RadioPodcast(action) => self.handle_radio_action(action, cx),
            AppEvent::Network(action) => self.handle_network_action(action, cx),
            AppEvent::Zones(action) => self.handle_zones_action(action, cx),
            AppEvent::Plugin(action) => self.handle_plugin_action(action, cx),
            AppEvent::Rhine(action) => self.handle_rhine_action(action),
            AppEvent::MiniCommand(cmd) => self.handle_mini_command(cmd, cx),
            AppEvent::LyricsTransport(act) => self.handle_lyrics_transport(act, cx),
            AppEvent::DspSelectTab(tab) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.active_tab = tab;
                }
            }
            AppEvent::DspToggleEnabled(en) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.dsp_enabled = en;
                    g.dsp_workspace.direct_mode = !en;
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspToggleEq(en) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.eq_enabled = en;
                    if en {
                        g.dsp_workspace.dsp_enabled = true;
                        g.dsp_workspace.direct_mode = false;
                    }
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspSetEqMode(mode) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.eq_mode = mode;
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspSetEqPreamp(db) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.eq_preamp_db = db.clamp(-18.0, 18.0);
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspSelectBand(idx) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.selected_band_idx = idx;
                }
            }
            AppEvent::DspUpdateEqBand(idx, band) => {
                if let Ok(mut g) = self.shared.lock() {
                    if let Some(slot) = g.dsp_workspace.eq_bands.get_mut(idx) {
                        *slot = band;
                        g.dsp_workspace.dirty = true;
                    }
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspApplyPreset(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    if let Some(p) = g
                        .dsp_workspace
                        .eq_presets
                        .iter()
                        .find(|p| p.id == id)
                        .cloned()
                    {
                        g.dsp_workspace.active_eq_preset_id = p.id;
                        g.dsp_workspace.eq_preamp_db = p.preamp_db;
                        g.dsp_workspace.eq_bands = p.bands;
                        g.dsp_workspace.dirty = true;
                    }
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspSelectNode(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.selected_node_id = Some(id);
                }
            }
            AppEvent::DspToggleNode(id, enabled) => {
                if let Ok(mut g) = self.shared.lock() {
                    if let Some(node) = g.dsp_workspace.nodes.iter_mut().find(|n| n.id == id) {
                        node.enabled = enabled;
                        node.active = enabled;
                        g.dsp_workspace.dirty = true;
                    }
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspMoveNode(from, to) => {
                if let Ok(mut g) = self.shared.lock() {
                    move_dsp_node(&mut g.dsp_workspace.nodes, from, to);
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspAddNode(kind) => {
                if let Ok(mut g) = self.shared.lock() {
                    let next_id = format!(
                        "node-{}-{}",
                        g.dsp_workspace.nodes.len() + 1,
                        now_epoch_ms()
                    );
                    g.dsp_workspace
                        .nodes
                        .push(DspNodeView::new(next_id.clone(), kind));
                    g.dsp_workspace.selected_node_id = Some(next_id);
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspRemoveNode(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.nodes.retain(|n| n.id != id);
                    if g.dsp_workspace.selected_node_id.as_deref() == Some(&id) {
                        g.dsp_workspace.selected_node_id =
                            g.dsp_workspace.nodes.first().map(|n| n.id.clone());
                    }
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspSearchOpra(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.opra_query = q;
                }
            }
            AppEvent::DspApplyOpra(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.active_opra_id = Some(id);
                    g.dsp_workspace.eq_enabled = true;
                    g.dsp_workspace.dsp_enabled = true;
                    g.dsp_workspace.direct_mode = false;
                    g.dsp_workspace.dirty = true;
                }
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::DspApply => {
                self.sync_dsp_to_runtime(cx);
            }
            AppEvent::AppearanceTab(tab) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_tab = tab;
                    if tab == AppearanceWorkspaceTab::Adjust {
                        g.appearance_workspace.active_part = AppearancePartId::Overview;
                    } else if g.appearance_workspace.active_part == AppearancePartId::Overview {
                        g.appearance_workspace.active_part = AppearancePartId::AppearanceTheme;
                    }
                }
                self.sync_shell_chrome(cx);
            }
            AppEvent::AppearanceTone(tone) => {
                let mode = match tone {
                    ThemeTone::PureWhite => ThemeMode::Light,
                    ThemeTone::Dark => ThemeMode::Dark,
                };
                let menu_open = self.shell.read(cx).model.menu_open;
                self.apply_theme_and_menu(self.preset_id, mode, menu_open, cx);
            }
            AppEvent::AppearancePreset(id) => {
                if let Some(preset) = BuiltInThemePresetId::from_str_id(&id) {
                    let menu_open = self.shell.read(cx).model.menu_open;
                    let mode = match preset {
                        BuiltInThemePresetId::PaperLight | BuiltInThemePresetId::ZenMinimal => {
                            ThemeMode::Light
                        }
                        _ => self.theme_mode,
                    };
                    self.apply_theme_and_menu(preset, mode, menu_open, cx);
                }
            }
            AppEvent::AppearancePart(part) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.active_part = part;
                }
            }
            AppEvent::AppearanceDomain(dom) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.studio_domain = dom;
                }
            }
            AppEvent::AppearanceCoverAccent(en) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.cover_accent_enabled = en;
                }
            }
            AppEvent::AppearanceCamera(cam) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.camera = cam.clamp();
                }
                self.sync_shell_chrome(cx);
            }
            AppEvent::AppearanceUndo => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.can_redo = true;
                    g.appearance_workspace.dirty = false;
                }
            }
            AppEvent::AppearanceRedo => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.can_undo = true;
                }
            }
            AppEvent::AppearanceSave => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.dirty = false;
                }
            }
            AppEvent::SettingsSection(sec) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.active_section = sec;
                }
            }
            AppEvent::SettingsSearch(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.search_query = q;
                }
            }
            AppEvent::SettingsToggleBool(key, val) => {
                if let Ok(mut g) = self.shared.lock() {
                    match key {
                        "launch_at_login" => g.settings_workspace.launch_at_login = val,
                        "close_to_tray" => g.settings_workspace.close_to_tray = val,
                        "use_cover_theme" => g.settings_workspace.use_cover_theme = val,
                        "window_transparency" => g.settings_workspace.window_transparency = val,
                        "desktop_lyrics_enabled" => {
                            g.settings_workspace.desktop_lyrics_enabled = val;
                        }
                        "wasapi_exclusive" => g.settings_workspace.wasapi_exclusive = val,
                        "smtc_enabled" => g.settings_workspace.smtc_enabled = val,
                        _ => {}
                    }
                }
                if key == "desktop_lyrics_enabled" {
                    if val {
                        self.open_or_focus_desktop_lyrics(cx);
                    } else {
                        self.close_desktop_lyrics(cx);
                    }
                }
            }
            AppEvent::OpenDspTool => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
            }
            AppEvent::ShowDesktopLyrics(show) => {
                if show {
                    self.open_or_focus_desktop_lyrics(cx);
                } else {
                    self.close_desktop_lyrics(cx);
                }
            }
            AppEvent::ShowMiniPlayer(show) => {
                if show {
                    self.open_or_focus_mini_player(cx);
                } else {
                    self.close_mini_player(cx);
                }
            }
        }
    }

    fn handle_shell_action(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ShellAction::ToggleMenu => {
                self.shell
                    .update(cx, |sh, _| sh.model.menu_open = !sh.model.menu_open);
            }
            ShellAction::SelectPage(page_id) => {
                let current = self.shell.read(cx).model.active_page_id.clone();
                if current != page_id {
                    self.history_back.push(current);
                    self.history_forward.clear();
                }
                self.navigate_to_page(&page_id, cx);
            }
            ShellAction::NavigateBack => {
                let (playing_open, has_tool) = self
                    .shared
                    .lock()
                    .map(|g| (g.playing_page_open, g.active_tool.is_some()))
                    .unwrap_or((false, false));
                if playing_open {
                    self.set_playing_page_open(false, cx);
                } else if has_tool {
                    self.set_active_tool(None, cx);
                } else if let Some(prev) = self.history_back.pop() {
                    let current = self.shell.read(cx).model.active_page_id.clone();
                    self.history_forward.push(current);
                    self.navigate_to_page(&prev, cx);
                }
            }
            ShellAction::NavigateForward => {
                if let Some(next) = self.history_forward.pop() {
                    let current = self.shell.read(cx).model.active_page_id.clone();
                    self.history_back.push(current);
                    self.navigate_to_page(&next, cx);
                }
            }
            ShellAction::ToggleGroup(group_id) => {
                self.shell.update(cx, |sh, _| {
                    if let Some(pos) = sh.model.expanded_groups.iter().position(|g| g == &group_id)
                    {
                        sh.model.expanded_groups.remove(pos);
                    } else {
                        sh.model.expanded_groups.push(group_id);
                    }
                });
            }
            ShellAction::OpenImportDialog => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::Import);
                });
            }
            ShellAction::OpenNavigationEditor => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::NavigationPages);
                });
            }
            ShellAction::OpenLogin => {
                self.navigate_to_page("login", cx);
            }
            ShellAction::OpenTool(tool) => {
                let next = if self.shell.read(cx).model.active_tool == Some(tool) {
                    None
                } else {
                    Some(tool)
                };
                if next == Some(TitleBarTool::Dsp)
                    && let Ok(mut g) = self.shared.lock()
                {
                    g.dsp_workspace.active_tab = AudioWorkspaceTab::Overview;
                }
                self.set_active_tool(next, cx);
            }
            ShellAction::ToggleNotifications => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.task_center_open = !dh.model.task_center_open;
                });
                let open = self.dialogs_host.read(cx).model.task_center_open;
                self.shell
                    .update(cx, |sh, _| sh.model.notifications_open = open);
            }
            ShellAction::WindowMinimize => window.minimize_window(),
            ShellAction::WindowMaximizeOrRestore => window.zoom_window(),
            ShellAction::WindowClose => {
                let close_to_tray = !self.is_tour_mode
                    && self
                        .shared
                        .lock()
                        .map(|g| g.settings_workspace.close_to_tray)
                        .unwrap_or(false);
                if close_to_tray {
                    window.minimize_window();
                } else {
                    window.remove_window();
                }
            }
            ShellAction::OpenPlayingPage => self.set_playing_page_open(true, cx),
            ShellAction::ExitPlayingPage => self.set_playing_page_open(false, cx),
            ShellAction::TogglePlayPause => self.toggle_play_pause(cx),
            ShellAction::PreviousTrack => self.step_track(-1, cx),
            ShellAction::NextTrack => self.step_track(1, cx),
            ShellAction::SeekRatio(r) => self.seek_ratio(f64::from(r), cx),
            ShellAction::ToggleFavorite => self.toggle_favorite(cx),
            ShellAction::CyclePlayMode => self.cycle_play_mode(cx),
            ShellAction::ToggleVolumeDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.volume_drawer_open = !sh.model.volume_drawer_open;
                });
            }
            ShellAction::SetVolume(v) => self.set_volume(f64::from(v), cx),
            ShellAction::SetVolumeUnity => self.set_volume(1.0, cx),
            ShellAction::ToggleMute => {
                let current = f64::from(self.shell.read(cx).model.playback.volume);
                if let Some(prev) = self.muted_restore_volume.take() {
                    self.set_volume(prev.clamp(0.05, 1.0), cx);
                } else {
                    self.muted_restore_volume = Some(current);
                    self.set_volume(0.0, cx);
                }
            }
            ShellAction::ToggleQueueDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = !sh.model.queue.open;
                    if sh.model.queue.open {
                        sh.model.hifi.open = false;
                    }
                });
            }
            ShellAction::QueuePlayEntry(entry_id) => {
                if let Some(idx) = self
                    .shell
                    .read(cx)
                    .model
                    .queue
                    .rows
                    .iter()
                    .position(|r| r.queue_entry_id == entry_id)
                {
                    self.activate_track_index(idx, cx);
                }
            }
            ShellAction::QueueRemoveEntry(entry_id) => {
                let removed_idx = self
                    .shell
                    .read(cx)
                    .model
                    .queue
                    .rows
                    .iter()
                    .position(|r| r.queue_entry_id == entry_id);
                if let (Some(rt), Some(idx)) = (&self.runtime, removed_idx) {
                    let _ = rt.app().playback().remove_queue_index(idx, None);
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows.retain(|r| r.queue_entry_id != entry_id);
                    for (idx, row) in sh.model.queue.rows.iter_mut().enumerate() {
                        row.index = idx;
                    }
                    sh.model.queue.total = sh.model.queue.rows.len();
                    if let Some(cur) = sh.model.queue.current_index {
                        if sh.model.queue.rows.is_empty() {
                            sh.model.queue.current_index = None;
                        } else if cur >= sh.model.queue.rows.len() {
                            sh.model.queue.current_index = Some(sh.model.queue.rows.len() - 1);
                        }
                    }
                });
            }
            ShellAction::QueueClear => {
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().playback().pause();
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows.clear();
                    sh.model.queue.total = 0;
                    sh.model.queue.current_index = None;
                    sh.model.playback.is_playing = false;
                });
            }
            ShellAction::QueueRefresh => {
                let tracks = self.local_pages.read(cx).model.tracks.clone();
                let active_id = self.shell.read(cx).model.playback.track_id.clone();
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows = tracks
                        .iter()
                        .enumerate()
                        .map(|(idx, tr)| QueueRowViewModel {
                            index: idx,
                            track_id: tr.id.clone(),
                            queue_entry_id: format!("q-{idx}"),
                            title: tr.title.clone(),
                            artist: tr.artist.clone(),
                            cover_url: tr.cover_url.clone(),
                        })
                        .collect();
                    sh.model.queue.total = sh.model.queue.rows.len();
                    sh.model.queue.current_index = active_id
                        .as_deref()
                        .and_then(|aid| sh.model.queue.rows.iter().position(|r| r.track_id == aid));
                    sh.model.queue.revision = sh.model.queue.revision.saturating_add(1);
                });
            }
            ShellAction::QueueLocateCurrent => {
                self.shell.update(cx, |sh, _| {
                    if let Some(idx) = sh.model.queue.current_index {
                        sh.model.queue.selected_entry_id = sh
                            .model
                            .queue
                            .rows
                            .get(idx)
                            .map(|r| r.queue_entry_id.clone());
                    }
                });
            }
            ShellAction::QueueSavePlaylist => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::QueueSavePlaylist);
                });
            }
            ShellAction::QueueOpenSessions => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::QueueWorkspace);
                });
            }
            ShellAction::ToggleHifiPanel => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = !sh.model.hifi.open;
                    if sh.model.hifi.open {
                        sh.model.queue.open = false;
                    }
                });
            }
            ShellAction::SelectHifiTab(tab) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.active_tab = tab;
                });
            }
            ShellAction::ResizeHifiPanel(w) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.width_px = w.clamp(280.0, 560.0);
                });
            }
            ShellAction::ToggleDesktopLyrics => {
                if self.desktop_lyrics_win.is_some() {
                    self.close_desktop_lyrics(cx);
                } else {
                    self.open_or_focus_desktop_lyrics(cx);
                }
            }
            ShellAction::OpenEqualizer => {
                self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                }
            }
            ShellAction::OpenMiniPlayer => {
                if self.mini_player_win.is_some() {
                    self.close_mini_player(cx);
                } else {
                    self.open_or_focus_mini_player(cx);
                }
            }
            ShellAction::TriggerPageDock(action_id) => match action_id.as_str() {
                "toggle-preview-tone" => {
                    let next_mode = if self.theme_mode == ThemeMode::Light {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    };
                    let menu_open = self.shell.read(cx).model.menu_open;
                    self.apply_theme_and_menu(self.preset_id, next_mode, menu_open, cx);
                }
                "toggle-3d-preview" => {
                    if let Ok(mut g) = self.shared.lock() {
                        let next = !g.appearance_workspace.camera.exploded_3d;
                        g.appearance_workspace.camera.exploded_3d = next;
                        if next {
                            g.appearance_workspace.camera.yaw_deg = -18.0;
                            g.appearance_workspace.camera.pitch_deg = 12.0;
                        } else {
                            g.appearance_workspace.camera.restore_2d();
                        }
                    }
                    self.sync_shell_chrome(cx);
                }
                "reset-preview" => {
                    if let Ok(mut g) = self.shared.lock() {
                        g.appearance_workspace.camera.restore_2d();
                        g.appearance_workspace.active_part = AppearancePartId::Overview;
                    }
                    self.sync_shell_chrome(cx);
                }
                "theme-undo" => self.dispatch_app_event(AppEvent::AppearanceUndo, window, cx),
                "theme-redo" => self.dispatch_app_event(AppEvent::AppearanceRedo, window, cx),
                "theme-apply" => self.dispatch_app_event(AppEvent::AppearanceSave, window, cx),
                _ => {}
            },
            ShellAction::TogglePluginFlyout(_) => {}
        }
    }

    fn handle_local_action(&mut self, action: LocalPagesAction, cx: &mut Context<Self>) {
        match action {
            LocalPagesAction::NavigateRoute(route) => {
                self.local_pages.update(cx, |lp, _| lp.model.route = route);
            }
            LocalPagesAction::SetSearchQuery(q) => {
                self.local_pages
                    .update(cx, |lp, _| lp.model.search_query = q);
            }
            LocalPagesAction::ToggleOnlineSearch => {
                self.local_pages.update(cx, |lp, _| {
                    lp.model.online_search_enabled = !lp.model.online_search_enabled;
                });
            }
            LocalPagesAction::CycleSortOrder => {
                self.local_pages.update(cx, |lp, _| {
                    let next = match lp.model.sort_label.as_str() {
                        "名称 A-Z" => "名称 Z-A",
                        "名称 Z-A" => "艺术家",
                        "艺术家" => "时长",
                        _ => "名称 A-Z",
                    };
                    lp.model.sort_label = next.into();
                    match next {
                        "名称 Z-A" => {
                            lp.model.tracks.sort_by(|a, b| b.title.cmp(&a.title));
                            lp.model.albums.sort_by(|a, b| b.title.cmp(&a.title));
                            lp.model.artists.sort_by(|a, b| b.name.cmp(&a.name));
                        }
                        "艺术家" => {
                            lp.model.tracks.sort_by(|a, b| a.artist.cmp(&b.artist));
                            lp.model.albums.sort_by(|a, b| a.artist.cmp(&b.artist));
                            lp.model.artists.sort_by(|a, b| a.name.cmp(&b.name));
                        }
                        "时长" => {
                            lp.model.tracks.sort_by(|a, b| {
                                b.duration_sec
                                    .partial_cmp(&a.duration_sec)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                        }
                        _ => {
                            lp.model.tracks.sort_by(|a, b| a.title.cmp(&b.title));
                            lp.model.albums.sort_by(|a, b| a.title.cmp(&b.title));
                            lp.model.artists.sort_by(|a, b| a.name.cmp(&b.name));
                        }
                    }
                    lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                });
            }
            LocalPagesAction::RefreshLibrary => {
                if let Some(rt) = self.runtime.clone() {
                    let live = load_initial_live_tracks(&rt);
                    if !live.is_empty() {
                        let mut fresh = self.seed_bundle.clone();
                        hydrate_bundle_from_live_runtime(&rt, &live, &mut fresh);
                        self.local_pages.update(cx, |lp, _| {
                            lp.model.tracks = fresh.local_pages.tracks.clone();
                            lp.model.albums = fresh.local_pages.albums.clone();
                            lp.model.artists = fresh.local_pages.artists.clone();
                            lp.model.total_library_tracks = fresh.local_pages.total_library_tracks;
                            lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                        });
                        self.shell.update(cx, |sh, _| {
                            sh.model.queue.rows = fresh.shell_queue.rows;
                            sh.model.queue.total = fresh.shell_queue.total;
                            sh.model.queue.revision = sh.model.queue.revision.saturating_add(1);
                        });
                    }
                }
            }
            LocalPagesAction::SetDisplayMode(mode) => {
                self.local_pages
                    .update(cx, |lp, _| lp.model.song_display_mode = mode);
            }
            LocalPagesAction::SetDetailSection(sec) => {
                self.local_pages
                    .update(cx, |lp, _| lp.model.detail_section = sec);
            }
            LocalPagesAction::SetRecentScope(scope) => {
                self.local_pages
                    .update(cx, |lp, _| lp.model.recent_scope = scope);
            }
            LocalPagesAction::PlayAllTracks => {
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.play_mode = PlayModeKind::ListLoop;
                });
                if let Some(rt) = &self.runtime {
                    let _ = rt
                        .app()
                        .playback()
                        .set_play_mode(PlaybackOrderMode::ListLoop);
                }
                self.activate_track_index(0, cx);
            }
            LocalPagesAction::ShuffleAllTracks => {
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.play_mode = PlayModeKind::Shuffle;
                });
                if let Some(rt) = &self.runtime {
                    let _ = rt
                        .app()
                        .playback()
                        .set_play_mode(PlaybackOrderMode::Shuffle);
                }
                let len = self.shell.read(cx).model.queue.rows.len();
                if len > 0 {
                    let pick = (now_epoch_ms().unsigned_abs() as usize) % len;
                    self.activate_track_index(pick, cx);
                }
            }
            LocalPagesAction::PlayTrack(track_id) => {
                if let Some(idx) = self
                    .shell
                    .read(cx)
                    .model
                    .queue
                    .rows
                    .iter()
                    .position(|r| r.track_id == track_id)
                {
                    self.activate_track_index(idx, cx);
                } else if let Some(idx) = self
                    .local_pages
                    .read(cx)
                    .model
                    .tracks
                    .iter()
                    .position(|t| t.id == track_id)
                {
                    self.activate_track_index(idx, cx);
                }
            }
            LocalPagesAction::OpenAlbum(album_id) => {
                self.local_pages.update(cx, |lp, _| {
                    if let Some(alb) = lp.model.albums.iter().find(|a| a.id == album_id).cloned() {
                        lp.model.selected_album = Some(alb);
                        lp.model.route = LocalPageRoute::SongList;
                        lp.model.detail_section = LibraryDetailSection::AlbumDetail;
                    }
                });
            }
            LocalPagesAction::OpenArtist(artist_id) => {
                self.local_pages.update(cx, |lp, _| {
                    if let Some(art) = lp.model.artists.iter().find(|a| a.id == artist_id).cloned()
                    {
                        lp.model.selected_artist = Some(art);
                        lp.model.route = LocalPageRoute::SongList;
                        lp.model.detail_section = LibraryDetailSection::ArtistDetail;
                    }
                });
            }
            LocalPagesAction::SelectGenre(genre) => {
                self.local_pages.update(cx, |lp, _| {
                    lp.model.active_genre = Some(genre);
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.detail_section = LibraryDetailSection::GenreBrowse;
                });
            }
            LocalPagesAction::RateTrack { track_id, stars } => {
                self.local_pages.update(cx, |lp, _| {
                    if let Some(tr) = lp.model.tracks.iter_mut().find(|t| t.id == track_id) {
                        tr.rating = stars.clamp(0, 5);
                        lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                    }
                });
            }
            LocalPagesAction::OpenImportSettings => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::Import);
                });
            }
            LocalPagesAction::OpenAnalyticsClear => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::ListeningStatsClear);
                });
            }
            LocalPagesAction::CreatePlaylist { aggregate } => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(if aggregate {
                        DialogKind::CreateAggregatePlaylist
                    } else {
                        DialogKind::PlaylistAction
                    });
                });
            }
            _ => {}
        }
    }

    fn handle_playing_action(&mut self, action: PlayingMusicAction, cx: &mut Context<Self>) {
        match action {
            PlayingMusicAction::Close => self.set_playing_page_open(false, cx),
            PlayingMusicAction::TogglePlayPause => self.toggle_play_pause(cx),
            PlayingMusicAction::PreviousTrack => self.step_track(-1, cx),
            PlayingMusicAction::NextTrack => self.step_track(1, cx),
            PlayingMusicAction::SeekSeconds(sec) => {
                let dur = self.playing_music.read(cx).model.duration_sec.max(1.0);
                self.seek_ratio((sec / dur).clamp(0.0, 1.0), cx);
            }
            PlayingMusicAction::ToggleVisualizer => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.visualizer_open = !m.visualizer_open;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::SetVisualizerMode(mode) => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.visualizer.mode = mode;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::ToggleCustomizer => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.customizer_open = !m.customizer_open;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::UpdateAppearance(app_cfg) => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.appearance = app_cfg;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::SetMvMode(mode) => {
                self.playing_music.update(cx, |pm, _| {
                    let mut m = pm.model.clone();
                    m.mv_mode = mode;
                    pm.update_model(m, false);
                });
            }
            PlayingMusicAction::SeekToLyricLine(idx) => {
                let sec = self
                    .playing_music
                    .read(cx)
                    .model
                    .lines
                    .get(idx)
                    .and_then(|l| l.start_sec)
                    .unwrap_or(0.0);
                let dur = self.playing_music.read(cx).model.duration_sec.max(1.0);
                self.seek_ratio((sec / dur).clamp(0.0, 1.0), cx);
            }
            PlayingMusicAction::ToggleFavorite => self.toggle_favorite(cx),
            PlayingMusicAction::ToggleMvOriginalAudio => {}
        }
    }

    fn handle_dialog_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        match action {
            DialogsAction::DismissModal => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None);
            }
            DialogsAction::SetOnboardingStep(step) => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.onboarding_step = step);
            }
            DialogsAction::SetCommandQuery(q) => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.command_query = q);
            }
            DialogsAction::ExecuteCommand(cmd_id) => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None);
                if cmd_id.contains("toggle-play") || cmd_id.contains("play-pause") {
                    self.toggle_play_pause(cx);
                } else if cmd_id.contains("next") {
                    self.step_track(1, cx);
                } else if cmd_id.contains("prev") {
                    self.step_track(-1, cx);
                } else if cmd_id.contains("eq") {
                    self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.active_tab = AudioWorkspaceTab::Equalizer;
                    }
                } else if cmd_id.contains("dsp") {
                    self.set_active_tool(Some(TitleBarTool::Dsp), cx);
                } else if cmd_id.contains("appearance") || cmd_id.contains("theme") {
                    self.set_active_tool(Some(TitleBarTool::Appearance), cx);
                } else if cmd_id.contains("settings") {
                    self.set_active_tool(Some(TitleBarTool::Settings), cx);
                } else if cmd_id.contains("import") {
                    self.dialogs_host.update(cx, |dh, _| {
                        dh.model.active_dialog = Some(DialogKind::Import)
                    });
                } else if let Some(target_page) = cmd_id.strip_prefix("nav.") {
                    self.navigate_to_page(target_page, cx);
                }
            }
            DialogsAction::ConfirmModal(kind) => {
                let dm = self.dialogs_host.read(cx).model.clone();
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None);
                match kind {
                    DialogKind::Import => {
                        if let Some(rt) = self.runtime.clone() {
                            let folders = dm.import_folders.clone();
                            let _ = rt.app().update_settings(|s| {
                                for f in &folders {
                                    if !s.library_folders.contains(f) {
                                        s.library_folders.push(f.clone());
                                    }
                                }
                            });
                            gpui_tokio::Tokio::spawn(cx, async move {
                                let _ = rt
                                    .app()
                                    .scan_configured_folders_async(ScanMode::Incremental)
                                    .await;
                            })
                            .detach();
                        }
                    }
                    DialogKind::QueueSavePlaylist
                    | DialogKind::PlaylistAction
                    | DialogKind::CreateAggregatePlaylist => {
                        let name = dm.playlist_name_input.trim().to_string();
                        if !name.is_empty() {
                            let track_count = self.shell.read(cx).model.queue.rows.len();
                            let cover = self.shell.read(cx).model.playback.cover_url.clone();
                            let is_agg = kind == DialogKind::CreateAggregatePlaylist;
                            self.local_pages.update(cx, |lp, _| {
                                lp.model.playlists.push(PlaylistCardItem {
                                    id: format!("pl-{}", now_epoch_ms()),
                                    title: name,
                                    track_count,
                                    is_aggregate: is_agg,
                                    rule_summary: is_agg.then(|| "Smart Aggregate Rule".into()),
                                    cover_url: cover,
                                });
                            });
                        }
                    }
                    DialogKind::ListeningStatsClear => {
                        self.local_pages.update(cx, |lp, _| {
                            lp.model.analytics.total_plays = 0;
                            lp.model.analytics.total_minutes = 0;
                            lp.model.analytics.distinct_tracks = 0;
                            lp.model.analytics.streak_days = 0;
                            lp.model.analytics.top_artists.clear();
                            lp.model.analytics.top_tracks.clear();
                            lp.model.analytics.daily_activity_minutes.clear();
                        });
                    }
                    DialogKind::ZoneCreate => {
                        let zname = dm.selected_zone_name.trim().to_string();
                        if !zname.is_empty()
                            && let Ok(mut g) = self.shared.lock()
                        {
                            let zid = format!("zone-{}", now_epoch_ms());
                            g.zones.zones.push(ZoneDeviceCard {
                                id: zid.clone(),
                                name: zname,
                                kind: ZoneKind::Bridge,
                                selected: false,
                                connected: true,
                                playing: false,
                                group_id: None,
                                track_title: None,
                                track_artist: None,
                                cover_url: None,
                                volume: 0.72,
                                volume_trim_db: 0.0,
                                peer_name: Some("local-bridge".into()),
                                telemetry: None,
                            });
                            g.zones.selected_zone_id = Some(zid);
                        }
                    }
                    DialogKind::TrackInfo => {
                        let ed = dm.track_editor;
                        self.local_pages.update(cx, |lp, _| {
                            if let Some(tr) =
                                lp.model.tracks.iter_mut().find(|t| t.id == ed.track_id)
                            {
                                tr.title = ed.title.clone();
                                tr.artist = ed.artist.clone();
                                tr.album = ed.album.clone();
                            }
                        });
                        self.shell.update(cx, |sh, _| {
                            if sh.model.playback.track_id.as_deref() == Some(&ed.track_id) {
                                sh.model.playback.title = ed.title;
                                sh.model.playback.artist = ed.artist;
                                sh.model.playback.album = ed.album;
                            }
                        });
                    }
                    _ => {}
                }
            }
            DialogsAction::ToggleTaskCenter => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.task_center_open = !dh.model.task_center_open;
                });
            }
            DialogsAction::ToggleDoNotDisturb => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.do_not_disturb = !dh.model.do_not_disturb;
                });
            }
            DialogsAction::ClearNotifications => {
                self.dialogs_host.update(cx, |dh, _| dh.model.tasks.clear());
            }
            DialogsAction::CloseExperienceFlyout => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.experience_flyout_open = false);
            }
            _ => {}
        }
    }

    fn handle_streaming_action(&mut self, action: StreamingAction, _cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            match action {
                StreamingAction::SelectTab(tab) => {
                    g.streaming.active_tab = tab;
                    g.streaming.detail = None;
                }
                StreamingAction::SelectProvider(pid) => g.streaming.active_provider_id = pid,
                StreamingAction::UpdateSearchQuery(q) => g.streaming.search_query = q,
                StreamingAction::SetSearchKind(k) => g.streaming.search_kind = k,
                StreamingAction::RequestLogin(_) => g.active_page_id = "login".into(),
                StreamingAction::CloseDetail => g.streaming.detail = None,
                _ => {}
            }
        }
    }

    fn handle_login_action(&mut self, action: LoginAction, _cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            match action {
                LoginAction::SelectProvider(id) => g.login.selected_provider_id = Some(id),
                LoginAction::BackToProviders => g.login.selected_provider_id = None,
                LoginAction::SelectMethod(m) => g.login.active_method = m,
                LoginAction::AcceptDisclaimer => g.login.disclaimer_accepted = true,
                LoginAction::ContinueAfterSuccess => g.active_page_id = "streaming-home".into(),
                _ => {}
            }
        }
    }

    fn handle_radio_action(&mut self, action: RadioPodcastAction, cx: &mut Context<Self>) {
        let mut play_station_meta: Option<(String, String)> = None;
        if let Ok(mut g) = self.shared.lock() {
            match action {
                RadioPodcastAction::SelectTab(tab) => g.radio_podcast.tab = tab,
                RadioPodcastAction::UpdateStationName(s) => g.radio_podcast.station_name_input = s,
                RadioPodcastAction::UpdateStationUrl(s) => g.radio_podcast.station_url_input = s,
                RadioPodcastAction::ToggleAllowHttp(allow) => {
                    g.radio_podcast.allow_insecure_http = allow;
                }
                RadioPodcastAction::AddStation => {
                    let name = g.radio_podcast.station_name_input.trim().to_string();
                    let url = g.radio_podcast.station_url_input.trim().to_string();
                    let allow_http = g.radio_podcast.allow_insecure_http;
                    if !url.is_empty() {
                        let id = format!("rad-{}", now_epoch_ms());
                        let label = if name.is_empty() { url.clone() } else { name };
                        g.radio_podcast.stations.push(RadioStationItem {
                            id,
                            name: label,
                            stream_url: url,
                            homepage: None,
                            country_code: None,
                            codec: Some("STREAM".into()),
                            bitrate_kbps: None,
                            tags: Vec::new(),
                            allow_insecure_http: allow_http,
                            favicon_url: None,
                        });
                        g.radio_podcast.station_name_input.clear();
                        g.radio_podcast.station_url_input.clear();
                    }
                }
                RadioPodcastAction::AddDirectoryStation(uuid) => {
                    if let Some(hit) = g
                        .radio_podcast
                        .directory_results
                        .iter()
                        .find(|r| r.station_uuid == uuid)
                        .cloned()
                    {
                        g.radio_podcast.stations.push(RadioStationItem {
                            id: format!("rad-{}", hit.station_uuid),
                            name: hit.name,
                            stream_url: hit.stream_url,
                            homepage: None,
                            country_code: hit.country_code,
                            codec: hit.codec,
                            bitrate_kbps: hit.bitrate_kbps,
                            tags: hit.tags,
                            allow_insecure_http: false,
                            favicon_url: None,
                        });
                    }
                }
                RadioPodcastAction::RemoveStation(id) => {
                    g.radio_podcast.stations.retain(|s| s.id != id);
                    if g.radio_podcast.active_station_id.as_deref() == Some(&id) {
                        g.radio_podcast.active_station_id = None;
                    }
                }
                RadioPodcastAction::PlayStation(id) => {
                    if let Some((name, url)) = g
                        .radio_podcast
                        .stations
                        .iter()
                        .find(|s| s.id == id)
                        .map(|st| (st.name.clone(), st.stream_url.clone()))
                    {
                        g.radio_podcast.active_station_id = Some(id);
                        play_station_meta = Some((name, url));
                    }
                }
                RadioPodcastAction::UpdateDirectoryQuery(s) => g.radio_podcast.directory_query = s,
                RadioPodcastAction::SelectPodcast(id) => {
                    g.radio_podcast.selected_podcast_id = Some(id);
                }
                RadioPodcastAction::UnsubscribeFeed(id) => {
                    g.radio_podcast.subscriptions.retain(|p| p.id != id);
                }
                _ => {}
            }
        }
        if let Some((title, stream_url)) = play_station_meta {
            self.shell.update(cx, |sh, _| {
                sh.model.playback.track_id = Some(stream_url);
                sh.model.playback.title = title;
                sh.model.playback.artist = "网络直播电台".into();
                sh.model.playback.is_live = true;
                sh.model.playback.is_playing = true;
            });
            self.sync_secondary_windows(cx);
        }
    }

    fn handle_network_action(&mut self, action: NetworkSourcesAction, cx: &mut Context<Self>) {
        let mut play_entry_meta: Option<(String, String, String, Option<String>)> = None;
        if let Ok(mut g) = self.shared.lock() {
            match action {
                NetworkSourcesAction::SwitchView(v) => g.network_sources.view_mode = v,
                NetworkSourcesAction::ToggleCreateForm => {
                    g.network_sources.form.show_create_form =
                        !g.network_sources.form.show_create_form;
                }
                NetworkSourcesAction::SelectProtocol(p) => g.network_sources.form.protocol = p,
                NetworkSourcesAction::SelectAuthKind(a) => g.network_sources.form.auth_kind = a,
                NetworkSourcesAction::UpdateFormField { field, value } => match field {
                    "name" => g.network_sources.form.name = value,
                    "host" => g.network_sources.form.host = value,
                    "port" => g.network_sources.form.port_input = value,
                    "rootPath" => g.network_sources.form.root_path = value,
                    "username" => g.network_sources.form.username = value,
                    "password" => g.network_sources.form.password = value,
                    _ => {}
                },
                NetworkSourcesAction::CreateAndTestProfile => {
                    let f = g.network_sources.form.clone();
                    if !f.host.trim().is_empty() {
                        let id = format!("net-{}", now_epoch_ms());
                        let name = if f.name.trim().is_empty() {
                            f.host.trim().to_string()
                        } else {
                            f.name.trim().to_string()
                        };
                        g.network_sources.profiles.push(NetworkProfileItem {
                            id,
                            name,
                            protocol: f.protocol,
                            host: f.host.trim().to_string(),
                            port: f.port_input.trim().parse::<u16>().ok(),
                            root_path: if f.root_path.trim().is_empty() {
                                "/".into()
                            } else {
                                f.root_path.trim().to_string()
                            },
                            credential_kind: f.auth_kind,
                            bookmarks: Vec::new(),
                            connected: true,
                            latency_ms: Some(4),
                            last_error: None,
                        });
                        g.network_sources.form.show_create_form = false;
                    }
                }
                NetworkSourcesAction::DeleteProfile(id) => {
                    g.network_sources.profiles.retain(|p| p.id != id);
                }
                NetworkSourcesAction::ClearCache => {
                    g.network_sources.cache_status.total_bytes = 0;
                    g.network_sources.cache_status.entry_count = 0;
                }
                NetworkSourcesAction::PlayEntry(id) => {
                    if let Some(e) = g.network_sources.entries.iter().find(|e| e.id == id) {
                        play_entry_meta = Some((
                            e.id.clone(),
                            e.title.clone().unwrap_or_else(|| e.name.clone()),
                            e.artist.clone().unwrap_or_else(|| e.profile_name.clone()),
                            e.cover_url.clone(),
                        ));
                    }
                }
                NetworkSourcesAction::EnterBrowse(id) => {
                    g.network_sources.browsing_profile_id = Some(id);
                    g.network_sources.view_mode = NetworkViewMode::Library;
                }
                NetworkSourcesAction::LeaveBrowse => {
                    g.network_sources.view_mode = NetworkViewMode::Profiles;
                }
                NetworkSourcesAction::NavigatePath(p) => g.network_sources.current_path = p,
                NetworkSourcesAction::UpdateLibraryQuery(q) => {
                    g.network_sources.library_query = q;
                }
                _ => {}
            }
        }
        if let Some((id, title, artist, cover)) = play_entry_meta {
            self.shell.update(cx, |sh, _| {
                sh.model.playback.track_id = Some(id);
                sh.model.playback.title = title;
                sh.model.playback.artist = artist;
                sh.model.playback.cover_url = cover;
                sh.model.playback.is_live = false;
                sh.model.playback.is_playing = true;
            });
            self.sync_secondary_windows(cx);
        }
    }

    fn handle_zones_action(&mut self, action: ZonesAction, cx: &mut Context<Self>) {
        match action {
            ZonesAction::OpenComposer => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::SyncGroupComposer);
                });
            }
            ZonesAction::SelectZone(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones.selected_zone_id = Some(id.clone());
                    for z in &mut g.zones.zones {
                        z.selected = z.id == id;
                    }
                }
            }
            ZonesAction::SelectGroup(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones.selected_group_id = Some(id);
                }
            }
            ZonesAction::ToggleZonePlayPause(id) => {
                let mut is_local = false;
                let mut next_play = false;
                if let Ok(mut g) = self.shared.lock()
                    && let Some(z) = g.zones.zones.iter_mut().find(|z| z.id == id)
                {
                    z.playing = !z.playing;
                    next_play = z.playing;
                    is_local = z.kind == ZoneKind::Local;
                }
                if is_local {
                    self.set_playing(next_play, cx);
                }
            }
            ZonesAction::SetZoneVolume { zone_id, volume } => {
                let mut is_local = false;
                if let Ok(mut g) = self.shared.lock()
                    && let Some(z) = g.zones.zones.iter_mut().find(|z| z.id == zone_id)
                {
                    z.volume = volume.clamp(0.0, 1.0);
                    is_local = z.kind == ZoneKind::Local;
                }
                if is_local {
                    self.set_volume(f64::from(volume), cx);
                }
            }
            ZonesAction::ToggleBridgeHost(hosting) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones.bridge_host.hosting = hosting;
                }
            }
            ZonesAction::ToggleRevealInvitation => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones.bridge_host.invitation_revealed =
                        !g.zones.bridge_host.invitation_revealed;
                }
            }
            ZonesAction::ToggleRemoteEnabled(enabled) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones.remote.enabled = enabled;
                    g.zones.remote.running = enabled;
                    g.zones.remote.discovery_status = if enabled {
                        "mDNS 已开启".into()
                    } else {
                        "未启动".into()
                    };
                }
            }
            ZonesAction::CreateZone => {
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.active_dialog = Some(DialogKind::ZoneCreate);
                });
            }
            ZonesAction::RemoveZone(id) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.zones
                        .zones
                        .retain(|z| z.id != id || z.kind == ZoneKind::Local);
                }
            }
            _ => {}
        }
    }

    fn handle_plugin_action(&mut self, action: PluginAction, cx: &mut Context<Self>) {
        let mut async_activate: Option<String> = None;
        if let Ok(mut g) = self.shared.lock() {
            match action {
                PluginAction::SelectTab(tab) => g.plugins.active_tab = tab,
                PluginAction::UpdateSearch(q) => g.plugins.search_query = q,
                PluginAction::SetCategory(c) => g.plugins.category_filter = c,
                PluginAction::SetAuthor(a) => g.plugins.author_filter = a,
                PluginAction::ToggleDevMode(en) => g.plugins.dev_mode = en,
                PluginAction::TogglePluginEnabled { plugin_id, enabled } => {
                    if let Some(p) = g.plugins.installed.iter_mut().find(|p| p.id == plugin_id) {
                        p.enabled = enabled;
                        p.status = if enabled {
                            "active".into()
                        } else {
                            "disabled".into()
                        };
                    }
                    if enabled {
                        async_activate = Some(plugin_id);
                    }
                }
                PluginAction::OpenPluginExperience(id) if id == "rhine-archive-ui" => {
                    g.active_page_id = "rhine-archive".into();
                }
                _ => {}
            }
        }
        if let (Some(rt), Some(pid)) = (self.runtime.clone(), async_activate) {
            gpui_tokio::Tokio::spawn(cx, async move {
                let _ = rt.plugin_manager().ensure_plugin_active(&pid).await;
            })
            .detach();
        }
    }

    fn handle_rhine_action(&mut self, action: RhineLabAction) {
        if let Ok(mut g) = self.shared.lock() {
            match action {
                RhineLabAction::ExitArchive => g.active_page_id = "local-home".into(),
                RhineLabAction::ToggleTone => {
                    g.rhine_archive.tone = match g.rhine_archive.tone {
                        RhineTone::Day => RhineTone::Night,
                        RhineTone::Night => RhineTone::Day,
                    };
                }
                RhineLabAction::SwitchMediaKind(k) => g.rhine_archive.media_kind = k,
                RhineLabAction::CameraOrbit { yaw_deg, tilt_deg } => {
                    g.rhine_archive.yaw_deg = yaw_deg;
                    g.rhine_archive.tilt_deg = tilt_deg;
                }
                _ => {}
            }
        }
    }

    fn handle_mini_command(&mut self, cmd: MiniPlayerCommand, cx: &mut Context<Self>) {
        match cmd {
            MiniPlayerCommand::TogglePlay => self.toggle_play_pause(cx),
            MiniPlayerCommand::Play => self.set_playing(true, cx),
            MiniPlayerCommand::Pause => self.set_playing(false, cx),
            MiniPlayerCommand::Previous => self.step_track(-1, cx),
            MiniPlayerCommand::Next => self.step_track(1, cx),
            MiniPlayerCommand::CyclePlayMode => self.cycle_play_mode(cx),
            MiniPlayerCommand::ToggleFavorite => self.toggle_favorite(cx),
            MiniPlayerCommand::Seek { value } => {
                let dur = self.shell.read(cx).model.playback.duration_sec.max(1.0);
                self.seek_ratio((value / dur).clamp(0.0, 1.0), cx);
            }
            MiniPlayerCommand::SetVolume { value } => self.set_volume(value, cx),
            MiniPlayerCommand::SetPlayMode { .. } => self.cycle_play_mode(cx),
        }
    }

    fn handle_lyrics_transport(
        &mut self,
        act: DesktopLyricsTransportAction,
        cx: &mut Context<Self>,
    ) {
        match act {
            DesktopLyricsTransportAction::PlayPause => self.toggle_play_pause(cx),
            DesktopLyricsTransportAction::Previous => self.step_track(-1, cx),
            DesktopLyricsTransportAction::Next => self.step_track(1, cx),
        }
    }

    fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        let next = !self.shell.read(cx).model.playback.is_playing;
        self.set_playing(next, cx);
    }

    fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        if let Some(rt) = &self.runtime {
            let pb = rt.app().playback();
            let _ = if playing { pb.play() } else { pb.pause() };
        }
        self.shell
            .update(cx, |sh, _| sh.model.playback.is_playing = playing);
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.is_playing = playing;
            pm.update_model(m, false);
        });
        self.sync_secondary_windows(cx);
    }

    fn step_track(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.shell.read(cx).model.queue.rows.len();
        if len == 0 {
            return;
        }
        let next = ((self.active_track_index as isize + delta).rem_euclid(len as isize)) as usize;
        self.activate_track_index(next, cx);
    }

    fn sync_dsp_to_runtime(&mut self, cx: &mut Context<Self>) {
        let dsp_snap = self.shared.lock().ok().map(|g| g.dsp_workspace.clone());
        let Some(dsp) = dsp_snap else {
            return;
        };
        let active_nodes = dsp.nodes.iter().filter(|n| n.enabled).count();
        self.shell.update(cx, |sh, _| {
            sh.model.hifi.dsp_active = dsp.dsp_enabled && !dsp.direct_mode;
            sh.model.hifi.chips = vec![
                HifiStatusChip {
                    label: format!(
                        "{}k/{}b",
                        sh.model.hifi.sample_rate_hz / 1000,
                        sh.model.hifi.bit_depth
                    ),
                    tone: HifiStatusTone::Success,
                    tooltip: None,
                },
                HifiStatusChip {
                    label: if dsp.dsp_enabled && !dsp.direct_mode {
                        format!("DSP {active_nodes} Nodes")
                    } else {
                        "Direct 直通".into()
                    },
                    tone: HifiStatusTone::Success,
                    tooltip: None,
                },
            ];
        });

        let mut ack_msg = if dsp.dsp_enabled && !dsp.direct_mode {
            format!("DSP 链路已更新 · {active_nodes} 节点激活")
        } else {
            "所有改动已保存 · Direct 直通模式".into()
        };

        if let Some(rt) = &self.runtime {
            let processing = AudioProcessingSettings {
                dsp_enabled: dsp.dsp_enabled && !dsp.direct_mode,
                direct_mode: dsp.direct_mode || !dsp.dsp_enabled,
                clip_guard: dsp.clip_guard,
                eq_enabled: dsp.eq_enabled,
                eq_mode: match dsp.eq_mode {
                    EqMode::Graphic => "graphic".into(),
                    EqMode::Parametric => "parametric".into(),
                },
                eq_preamp: dsp.eq_preamp_db,
                eq_bands: dsp
                    .eq_bands
                    .iter()
                    .map(|b| TaeEqBand {
                        frequency: b.frequency,
                        gain: b.gain,
                        q: b.q,
                        filter_type: b.filter_type.as_str().into(),
                        enabled: b.enabled,
                        channel_mask: None,
                    })
                    .collect(),
                ..AudioProcessingSettings::default()
            };
            let graph = DspGraphConfig {
                enabled: dsp.dsp_enabled && !dsp.direct_mode,
                bypass_all: dsp.direct_mode || !dsp.dsp_enabled,
                ..DspGraphConfig::default()
            };
            if let Err(err) = rt
                .app()
                .playback()
                .apply_dsp_state(processing, graph, false)
            {
                warn!("apply_dsp_state returned warning: {err}");
            } else {
                ack_msg = format!("DSP 已同步到音频引擎 · {active_nodes} 节点");
            }
        }

        if let Ok(mut g) = self.shared.lock() {
            g.dsp_workspace.dirty = false;
            g.dsp_workspace.status_message = ack_msg;
        }
    }

    fn activate_track_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        let rows = self.shell.read(cx).model.queue.rows.clone();
        let Some(row) = rows.get(idx).cloned() else {
            return;
        };
        let meta = self
            .local_pages
            .read(cx)
            .model
            .tracks
            .iter()
            .find(|t| t.id == row.track_id)
            .cloned();
        let album = meta.as_ref().map(|t| t.album.clone()).unwrap_or_default();
        let duration_sec = meta
            .as_ref()
            .map(|t| t.duration_sec.max(1.0))
            .unwrap_or(180.0);
        let format_badge = meta
            .as_ref()
            .map(|t| t.format_badge.clone())
            .unwrap_or_else(|| "FLAC · 96k/24b".into());

        self.active_track_index = idx;
        if let Some(rt) = &self.runtime {
            let order_mode = match self.shell.read(cx).model.playback.play_mode {
                PlayModeKind::Sequential => PlaybackOrderMode::Sequential,
                PlayModeKind::ListLoop => PlaybackOrderMode::ListLoop,
                PlayModeKind::RepeatOne => PlaybackOrderMode::Repeat,
                PlayModeKind::Shuffle => PlaybackOrderMode::Shuffle,
                PlayModeKind::Heart => PlaybackOrderMode::Heart,
            };
            let items: Vec<QueueInsertItem> = rows
                .iter()
                .map(|r| QueueInsertItem {
                    track_id: r.track_id.clone(),
                    snapshot_json: None,
                })
                .collect();
            let _ = rt
                .app()
                .playback()
                .load_tracks(&items, idx, order_mode, "library", true);
        }

        // Resolve local/embedded lyrics for the newly activated track when runtime DB is live.
        let resolved_lyrics = self.runtime.as_ref().and_then(|rt| {
            let rec = get_track_by_id(rt.app().db(), &row.track_id)
                .ok()
                .flatten()?;
            let session = rt.app().lyrics().resolve_track_lyrics(&TrackLyricsRequest {
                track_id: row.track_id.clone(),
                audio_path: (!rec.portable_path.is_empty())
                    .then(|| PathBuf::from(rec.portable_path)),
                ..TrackLyricsRequest::default()
            });
            (!session.lines.is_empty()).then_some(session)
        });

        self.local_pages.update(cx, |lp, _| {
            lp.model.active_track_id = Some(row.track_id.clone());
        });
        self.shell.update(cx, |sh, _| {
            sh.model.playback.track_id = Some(row.track_id.clone());
            sh.model.playback.title = row.title.clone();
            sh.model.playback.artist = row.artist.clone();
            sh.model.playback.album = album.clone();
            sh.model.playback.cover_url = row.cover_url.clone();
            sh.model.playback.duration_sec = duration_sec;
            sh.model.playback.position_sec = 0.0;
            sh.model.playback.is_live = false;
            sh.model.playback.is_playing = true;
            sh.model.queue.current_index = Some(idx);
            sh.model.queue.selected_entry_id = Some(row.queue_entry_id.clone());
        });
        if let Ok(mut g) = self.shared.lock() {
            if let Some(z) = g.zones.zones.iter_mut().find(|z| z.kind == ZoneKind::Local) {
                z.playing = true;
                z.track_title = Some(row.title.clone());
                z.track_artist = Some(row.artist.clone());
                z.cover_url = row.cover_url.clone();
            }
        }
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.track_title = row.title.clone();
            m.track_artist = row.artist.clone();
            m.track_album = album;
            m.cover_url = row.cover_url.clone();
            m.quality_badge = format_badge;
            m.duration_sec = duration_sec;
            m.position_sec = 0.0;
            m.is_playing = true;
            if let Some(ref lyr) = resolved_lyrics {
                m.lines = lyr
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| LyricLineModel {
                        row_key: format!("live-l-{i}"),
                        start_sec: l.time,
                        end_sec: l.end_time,
                        timed: l.timed,
                        text: l.text.clone(),
                        translation: l.translation.clone(),
                        romanization: l.romanization.clone(),
                        words: l
                            .words
                            .as_deref()
                            .unwrap_or(&[])
                            .iter()
                            .map(|w| LyricWordItem {
                                text: w.text.clone(),
                                start_sec: w.time,
                                end_sec: w.end_time.unwrap_or(w.time + 0.35),
                            })
                            .collect(),
                        voices: Vec::new(),
                    })
                    .collect();
            }
            pm.update_model(m, true);
        });
        if let Some(lyr) = resolved_lyrics {
            self.seed_bundle.desktop_lyrics_session.lines = lyr
                .lines
                .iter()
                .enumerate()
                .map(|(i, l)| DesktopLyricsLine {
                    id: format!("live-dl-{i}"),
                    start_ms: l.time.map(|t| (t * 1000.0).round() as i64),
                    end_ms: l.end_time.map(|t| (t * 1000.0).round() as i64),
                    text: l.text.clone(),
                    translation: l.translation.clone(),
                    romanization: l.romanization.clone(),
                    words: l
                        .words
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .map(|w| DesktopLyricsWord {
                            text: w.text.clone(),
                            start_ms: (w.time * 1000.0).round() as i64,
                            end_ms: (w.end_time.unwrap_or(w.time + 0.35) * 1000.0).round() as i64,
                        })
                        .collect(),
                })
                .collect();
            self.seed_bundle.dynamic_island_lyrics.track_id = Some(row.track_id);
            self.seed_bundle.dynamic_island_lyrics.lines = lyr
                .lines
                .iter()
                .map(|l| DynamicIslandLyricLine {
                    time: l.time,
                    original: l.text.clone(),
                    translation: l.translation.clone(),
                    romanization: l.romanization.clone(),
                })
                .collect();
        }
        self.sync_secondary_windows(cx);
    }

    fn seek_ratio(&mut self, ratio: f64, cx: &mut Context<Self>) {
        let dur = self.shell.read(cx).model.playback.duration_sec.max(1.0);
        let pos = ratio.clamp(0.0, 1.0) * dur;
        if let Some(rt) = &self.runtime {
            let _ = rt.app().playback().seek(pos);
        }
        self.shell
            .update(cx, |sh, _| sh.model.playback.position_sec = pos);
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.position_sec = pos;
            pm.update_model(m, true);
        });
        self.sync_secondary_windows(cx);
    }

    fn set_volume(&mut self, vol: f64, cx: &mut Context<Self>) {
        let v = vol.clamp(0.0, 1.0);
        if let Some(rt) = &self.runtime {
            let _ = rt.app().playback().set_volume(v);
        }
        self.shell.update(cx, |sh, _| {
            sh.model.playback.volume = v as f32;
            sh.model.playback.muted = v <= 0.0001;
        });
        self.sync_secondary_windows(cx);
    }

    fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let liked = !self.shell.read(cx).model.playback.is_favorite;
        self.shell
            .update(cx, |sh, _| sh.model.playback.is_favorite = liked);
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.is_favorite = liked;
            pm.update_model(m, false);
        });
        self.sync_secondary_windows(cx);
    }

    fn cycle_play_mode(&mut self, cx: &mut Context<Self>) {
        self.shell.update(cx, |sh, _| {
            sh.model.playback.play_mode = match sh.model.playback.play_mode {
                PlayModeKind::Sequential => PlayModeKind::ListLoop,
                PlayModeKind::ListLoop => PlayModeKind::RepeatOne,
                PlayModeKind::RepeatOne => PlayModeKind::Shuffle,
                PlayModeKind::Shuffle => PlayModeKind::Heart,
                PlayModeKind::Heart => PlayModeKind::Sequential,
            };
        });
        self.sync_secondary_windows(cx);
    }

    fn open_or_focus_mini_player(&mut self, cx: &mut Context<Self>) {
        if self.mini_player_win.is_some() {
            return;
        }
        let settings = MiniPlayerSettings::default().normalized();
        let work_area = LogicalRect::new(
            0,
            0,
            MAIN_WINDOW_WIDTH_PX as i32,
            MAIN_WINDOW_HEIGHT_PX as i32,
        );
        let opts = MiniPlayerWindow::window_options(&settings, work_area);
        let eq = self.event_queue.clone();
        let snap = self.current_mini_snapshot(cx);
        let callbacks = MiniPlayerCallbacks {
            on_command: Some(Arc::new(move |cmd| {
                push_event(&eq, AppEvent::MiniCommand(cmd));
            })),
            ..Default::default()
        };
        if let Ok(handle) = cx.open_window(opts, move |_, cx| {
            cx.new(|_| {
                let mut w = MiniPlayerWindow::new(settings, work_area, callbacks);
                w.set_state(snap, now_epoch_ms().max(0) as u64);
                w
            })
        }) {
            self.mini_player_win = Some(handle);
        }
    }

    fn close_mini_player(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.mini_player_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    fn open_or_focus_desktop_lyrics(&mut self, cx: &mut Context<Self>) {
        if self.desktop_lyrics_win.is_some() {
            return;
        }
        let settings = DesktopLyricsSettingsV3::default().normalized();
        let bounds = LogicalRect::new(
            0,
            0,
            MAIN_WINDOW_WIDTH_PX as i32,
            MAIN_WINDOW_HEIGHT_PX as i32,
        );
        let opts = DesktopLyricsWindow::window_options(&settings, bounds, bounds);
        let eq = self.event_queue.clone();
        let session = self.seed_bundle.desktop_lyrics_session.clone();
        let clock = DesktopLyricsClockSnapshot {
            position_ms: self.shell.read(cx).model.playback.position_sec * 1000.0,
            duration_ms: self.shell.read(cx).model.playback.duration_sec * 1000.0,
            state: if self.shell.read(cx).model.playback.is_playing {
                DesktopLyricsTransportState::Playing
            } else {
                DesktopLyricsTransportState::Paused
            },
            ..self.seed_bundle.desktop_lyrics_clock
        };
        let callbacks = DesktopLyricsCallbacks {
            on_transport: Some(Arc::new(move |act| {
                push_event(&eq, AppEvent::LyricsTransport(act));
            })),
            ..Default::default()
        };
        if let Ok(handle) = cx.open_window(opts, move |_, cx| {
            cx.new(|_| {
                let mut w = DesktopLyricsWindow::new(settings, bounds, bounds, callbacks);
                w.set_session(session);
                w.push_clock(clock);
                w
            })
        }) {
            self.desktop_lyrics_win = Some(handle);
        }
    }

    fn close_desktop_lyrics(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.desktop_lyrics_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    fn open_or_focus_dynamic_island(&mut self, cx: &mut Context<Self>) {
        if self.dynamic_island_win.is_some() {
            return;
        }
        let config = DynamicIslandConfig::default().normalized();
        let bounds = LogicalRect::new(
            0,
            0,
            MAIN_WINDOW_WIDTH_PX as i32,
            MAIN_WINDOW_HEIGHT_PX as i32,
        );
        let opts = DynamicIslandWindow::window_options(&config, bounds);
        let eq = self.event_queue.clone();
        let snap = self.current_mini_snapshot(cx);
        let lyrics = self.seed_bundle.dynamic_island_lyrics.clone();
        let vis_bars: Vec<f32> = self
            .shell
            .read(cx)
            .model
            .playback
            .spectrum
            .iter()
            .take(6)
            .copied()
            .collect();
        let callbacks = DynamicIslandCallbacks {
            on_command: Some(Arc::new(move |cmd| {
                push_event(&eq, AppEvent::MiniCommand(cmd));
            })),
            ..Default::default()
        };
        if let Ok(handle) = cx.open_window(opts, move |_, cx| {
            cx.new(|_| {
                let mut w = DynamicIslandWindow::new(config, bounds, callbacks);
                w.set_state(snap, now_epoch_ms().max(0) as u64);
                w.lyrics = lyrics;
                w.set_visualizer_bars(&vis_bars);
                w.set_expanded(true, Instant::now());
                w
            })
        }) {
            self.dynamic_island_win = Some(handle);
        }
    }

    fn close_all_companion_windows(&mut self, cx: &mut Context<Self>) {
        self.close_mini_player(cx);
        self.close_desktop_lyrics(cx);
        if let Some(handle) = self.dynamic_island_win.take() {
            let _ = handle.update(cx, |_, win, _| win.remove_window());
        }
    }

    fn current_mini_snapshot(&self, cx: &App) -> MiniPlayerStateSnapshot {
        let sh = &self.shell.read(cx).model;
        let pb = &sh.playback;
        let mut snap = self.seed_bundle.mini_player_snapshot.clone();
        snap.captured_at_ms = Some(now_epoch_ms().max(0) as u64);
        snap.is_playing = pb.is_playing;
        snap.current_time = pb.position_sec;
        snap.duration = pb.duration_sec;
        snap.volume = f64::from(pb.volume);
        snap.favorite_liked = pb.is_favorite;
        snap.play_mode = match pb.play_mode {
            PlayModeKind::Sequential => MiniPlayerPlayMode::Sequential,
            PlayModeKind::ListLoop => MiniPlayerPlayMode::ListLoop,
            PlayModeKind::RepeatOne => MiniPlayerPlayMode::Repeat,
            PlayModeKind::Shuffle => MiniPlayerPlayMode::Shuffle,
            PlayModeKind::Heart => MiniPlayerPlayMode::Heart,
        };
        if let Some(t) = snap.track.as_mut() {
            t.id = pb.track_id.clone().unwrap_or_else(|| "tr-aurora".into());
            t.title = pb.title.clone();
            t.artist = pb.artist.clone();
            t.album = pb.album.clone();
            t.cover = pb.cover_url.clone();
        }
        snap.normalized()
    }

    fn sync_secondary_windows(&self, cx: &mut Context<Self>) {
        let now_ms = now_epoch_ms().max(0) as u64;
        let snap = self.current_mini_snapshot(cx);
        if let Some(handle) = &self.mini_player_win {
            let s = snap.clone();
            let _ = handle.update(cx, |w, _, cx| {
                w.set_state(s, now_ms);
                cx.notify();
            });
        }
        if let Some(handle) = &self.desktop_lyrics_win {
            let clock = DesktopLyricsClockSnapshot {
                position_ms: snap.current_time * 1000.0,
                duration_ms: snap.duration * 1000.0,
                state: if snap.is_playing {
                    DesktopLyricsTransportState::Playing
                } else {
                    DesktopLyricsTransportState::Paused
                },
                captured_at_ms: now_ms,
                ..self.seed_bundle.desktop_lyrics_clock
            };
            let _ = handle.update(cx, |w, _, cx| {
                w.push_clock(clock);
                cx.notify();
            });
        }
        if let Some(handle) = &self.dynamic_island_win {
            let vis_bars: Vec<f32> = self
                .shell
                .read(cx)
                .model
                .playback
                .spectrum
                .iter()
                .take(6)
                .copied()
                .collect();
            let s = snap;
            let _ = handle.update(cx, |w, _, cx| {
                w.set_state(s, now_ms);
                w.set_visualizer_bars(&vis_bars);
                cx.notify();
            });
        }
    }

    fn tick_live_state(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;

        if self.is_tour_mode {
            // Keep companion spring animations crisp without mutating tour playback position.
            let now_ms = now_epoch_ms().max(0) as u64;
            if let Some(handle) = &self.mini_player_win {
                let _ = handle.update(cx, |w, _, cx| {
                    let _ = w.step_animations(now, now_ms);
                    cx.notify();
                });
            }
            if let Some(handle) = &self.dynamic_island_win {
                let _ = handle.update(cx, |w, _, cx| {
                    let _ = w.tick(now, now_ms);
                    cx.notify();
                });
            }
            return;
        }

        // Poll native audio playback & visualization tap when `TwilightRuntime` is live.
        if let Some(rt) = &self.runtime {
            if let Ok(st) = rt.app().playback().tick(now_epoch_ms()) {
                let playing = matches!(
                    st.clock.state,
                    PlaybackTransportState::Playing | PlaybackTransportState::Loading
                );
                let pos = st.clock.position;
                let dur = st.clock.duration;
                self.shell.update(cx, |sh, _| {
                    if sh.model.playback.track_id.is_some() {
                        sh.model.playback.is_playing = playing;
                        sh.model.playback.position_sec = pos;
                        if dur > 0.0 {
                            sh.model.playback.duration_sec = dur;
                        }
                    }
                });
            }
            if let Ok(vis) = rt
                .app()
                .playback()
                .sample_visualization(&VisualizationOptions::default())
            {
                let spec: Vec<f32> = vis.spectrum.iter().take(256).map(|&v| v as f32).collect();
                let wave: Vec<f32> = vis.waveform.iter().take(256).map(|&v| v as f32).collect();
                self.shell.update(cx, |sh, _| {
                    sh.model.playback.spectrum = spec.clone();
                    sh.model.playback.waveform = wave.clone();
                });
            }
            if now.duration_since(self.last_telemetry_poll) >= Duration::from_millis(500) {
                self.last_telemetry_poll = now;
                if let Ok(Some(info)) = rt.app().playback().native_playback_info() {
                    let out = &info.output_info;
                    let rate = if out.actual_sample_rate > 0 {
                        out.actual_sample_rate
                    } else if info.source_sample_rate > 0 {
                        info.source_sample_rate
                    } else {
                        48_000
                    };
                    let bits = if out.actual_bit_depth > 0 {
                        out.actual_bit_depth as u16
                    } else if info.source_bit_depth > 0 {
                        info.source_bit_depth as u16
                    } else {
                        24
                    };
                    self.shell.update(cx, |sh, _| {
                        sh.model.hifi.sample_rate_hz = rate;
                        sh.model.hifi.bit_depth = bits;
                        if info.bitrate > 0 {
                            sh.model.hifi.bitrate_kbps =
                                info.bitrate.min(u64::from(u32::MAX)) as u32;
                        }
                        if !info.codec.is_empty() {
                            sh.model.hifi.codec = info.codec.to_ascii_uppercase();
                        }
                        sh.model.hifi.exclusive_mode = out.exclusive;
                        sh.model.hifi.output_released = out.output_released;
                        if !out.actual_backend.is_empty() {
                            sh.model.hifi.output_backend = out.actual_backend.clone();
                        }
                        if !out.actual_device_name.is_empty() {
                            sh.model.hifi.output_device = out.actual_device_name.clone();
                        }
                        if out.latency_ms > 0.0 {
                            sh.model.hifi.output_latency_text = format!("{:.1} ms", out.latency_ms);
                        }
                        sh.model.hifi.gapless_active = info.gapless_active;
                        sh.model.hifi.dsp_active = info.dsp_active;
                    });
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.output_stage.actual_sample_rate_hz = Some(rate);
                        if info.source_sample_rate > 0 {
                            g.dsp_workspace.output_stage.source_sample_rate_hz =
                                Some(info.source_sample_rate);
                        }
                    }
                }
            }
        } else if self.shell.read(cx).model.playback.is_playing {
            self.shell.update(cx, |sh, _| {
                let next = sh.model.playback.position_sec + dt;
                sh.model.playback.position_sec = if next > sh.model.playback.duration_sec {
                    0.0
                } else {
                    next
                };
            });
        }

        #[cfg(target_os = "windows")]
        self.poll_win32_integrations(cx);

        self.sync_secondary_windows(cx);
    }

    #[cfg(target_os = "windows")]
    fn poll_win32_integrations(&mut self, cx: &mut Context<Self>) {
        let mut pending = Vec::new();
        let pb = self.shell.read(cx).model.playback.clone();

        if let Some(hooks) = &mut self.win32 {
            while let Ok(ev) = hooks.smtc.events().try_recv() {
                match ev {
                    SmtcEvent::Button {
                        button: SmtcButton::Play,
                    } => pending.push(AppEvent::MiniCommand(MiniPlayerCommand::Play)),
                    SmtcEvent::Button {
                        button: SmtcButton::Pause,
                    } => {
                        pending.push(AppEvent::MiniCommand(MiniPlayerCommand::Pause));
                    }
                    SmtcEvent::Button {
                        button: SmtcButton::Previous,
                    } => {
                        pending.push(AppEvent::Shell(ShellAction::PreviousTrack));
                    }
                    SmtcEvent::Button {
                        button: SmtcButton::Next,
                    } => pending.push(AppEvent::Shell(ShellAction::NextTrack)),
                    SmtcEvent::Position { position_seconds } => {
                        pending.push(AppEvent::MiniCommand(MiniPlayerCommand::Seek {
                            value: position_seconds,
                        }));
                    }
                    _ => {}
                }
            }
            while let Ok(ev) = hooks.tray.events().try_recv() {
                match ev {
                    TrayEvent::TogglePlay => {
                        pending.push(AppEvent::Shell(ShellAction::TogglePlayPause));
                    }
                    TrayEvent::Previous => {
                        pending.push(AppEvent::Shell(ShellAction::PreviousTrack))
                    }
                    TrayEvent::Next => pending.push(AppEvent::Shell(ShellAction::NextTrack)),
                    TrayEvent::ToggleFavorite => {
                        pending.push(AppEvent::Shell(ShellAction::ToggleFavorite));
                    }
                    TrayEvent::ToggleDesktopLyrics => {
                        pending.push(AppEvent::Shell(ShellAction::ToggleDesktopLyrics));
                    }
                    TrayEvent::OpenMiniPlayer => {
                        pending.push(AppEvent::Shell(ShellAction::OpenMiniPlayer));
                    }
                    TrayEvent::OpenSettings => {
                        pending.push(AppEvent::Shell(ShellAction::OpenTool(
                            TitleBarTool::Settings,
                        )));
                    }
                    _ => {}
                }
            }
            while let Ok(hk) = hooks.hotkeys.events().try_recv() {
                match hk.action {
                    PlayerShortcutAction::PlayPause => {
                        pending.push(AppEvent::Shell(ShellAction::TogglePlayPause));
                    }
                    PlayerShortcutAction::Pause => {
                        pending.push(AppEvent::MiniCommand(MiniPlayerCommand::Pause));
                    }
                    PlayerShortcutAction::Previous => {
                        pending.push(AppEvent::Shell(ShellAction::PreviousTrack));
                    }
                    PlayerShortcutAction::Next => {
                        pending.push(AppEvent::Shell(ShellAction::NextTrack));
                    }
                    PlayerShortcutAction::ToggleDesktopLyrics => {
                        pending.push(AppEvent::Shell(ShellAction::ToggleDesktopLyrics));
                    }
                    _ => {}
                }
            }

            let update = SmtcUpdate {
                enabled: true,
                has_track: pb.track_id.is_some(),
                is_playing: pb.is_playing,
                is_loading: pb.is_buffering,
                can_next: true,
                can_previous: true,
                shuffle: matches!(pb.play_mode, PlayModeKind::Shuffle),
                auto_repeat_mode: match pb.play_mode {
                    PlayModeKind::RepeatOne => SmtcRepeatMode::Track,
                    PlayModeKind::ListLoop => SmtcRepeatMode::List,
                    _ => SmtcRepeatMode::None,
                },
                position_seconds: pb.position_sec,
                duration_seconds: pb.duration_sec,
                playback_rate: 1.0,
                title: pb.title.clone(),
                artist: pb.artist.clone(),
                album: pb.album.clone(),
                album_artist: String::new(),
                track_number: 1,
                cover_uri: pb.cover_url.clone().unwrap_or_default(),
            };
            hooks.smtc.update(update);
            hooks.tray.update(TrayMenuState {
                track_id: pb.track_id.clone(),
                track_title: Some(pb.title.clone()),
                track_artist: Some(pb.artist.clone()),
                is_playing: pb.is_playing,
                favorite_liked: pb.is_favorite,
                favorite_available: pb.favorite_supported,
                play_mode: match pb.play_mode {
                    PlayModeKind::Sequential => TrayPlayMode::Sequential,
                    PlayModeKind::ListLoop => TrayPlayMode::ListLoop,
                    PlayModeKind::RepeatOne => TrayPlayMode::Repeat,
                    PlayModeKind::Shuffle => TrayPlayMode::Shuffle,
                    PlayModeKind::Heart => TrayPlayMode::Heart,
                },
                desktop_lyrics_enabled: self.desktop_lyrics_win.is_some(),
                desktop_lyrics_locked: false,
                afterglow_active: false,
                ..Default::default()
            });
            if let (Some(tb), Some(hwnd_raw)) = (hooks.thumbbar.as_mut(), hooks.bound_hwnd_raw) {
                let hwnd = windows::Win32::Foundation::HWND(hwnd_raw as *mut std::ffi::c_void);
                let _ = tb.refresh(
                    hwnd,
                    &ThumbbarState {
                        enabled: true,
                        track_id: pb.track_id,
                        is_playing: pb.is_playing,
                        favorite_available: pb.favorite_supported,
                        favorite_liked: pb.is_favorite,
                        favorite_loading: false,
                        dark_system_ui: true,
                    },
                    false,
                );
            }
        }
        for ev in pending {
            push_event(&self.event_queue, ev);
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        if ctrl && key.eq_ignore_ascii_case("k") {
            self.dialogs_host.update(cx, |dh, _| {
                dh.model.active_dialog = match dh.model.active_dialog {
                    Some(DialogKind::CommandPalette) => None,
                    _ => Some(DialogKind::CommandPalette),
                };
            });
            cx.notify();
        } else if key == "?" {
            self.dialogs_host.update(cx, |dh, _| {
                dh.model.active_dialog = Some(DialogKind::ShortcutCheatSheet);
            });
            cx.notify();
        } else if key == "escape" {
            if self.dialogs_host.read(cx).model.active_dialog.is_some() {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None);
            } else if self.shell.read(cx).model.window.immersive {
                self.set_playing_page_open(false, cx);
            }
            cx.notify();
        } else if key == "space" && self.dialogs_host.read(cx).model.active_dialog.is_none() {
            self.toggle_play_pause(cx);
            cx.notify();
        }
    }
}

impl Render for TwilightDesktopApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dh_m = &self.dialogs_host.read(cx).model;
        let show_dialogs =
            dh_m.active_dialog.is_some() || dh_m.task_center_open || dh_m.experience_flyout_open;

        let mut root = div()
            .id("twilight-desktop-app")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.shell.clone());

        if show_dialogs {
            root = root.child(div().absolute().inset_0().child(self.dialogs_host.clone()));
        }

        let _ = &self.tour_covers;
        root
    }
}

/// Constructs `WindowOptions` matching Electron's frameless Acrylic `1495x883` shell.
pub fn main_window_options(cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(
        None,
        size(px(MAIN_WINDOW_WIDTH_PX), px(MAIN_WINDOW_HEIGHT_PX)),
        cx,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Twilight Echo".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_owns_titlebar_drag: true,
        is_resizable: true,
        is_minimizable: true,
        window_background: WindowBackgroundAppearance::Blurred,
        window_min_size: Some(size(px(760.0), px(692.0))),
        ..Default::default()
    }
}

fn render_routed_page_content(
    shared: &Arc<Mutex<RenderSharedState>>,
    _shell_model: &ShellViewModel,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let Ok(snap) = shared.lock() else {
        return div().into_any_element();
    };
    let eq = snap.event_queue.clone();

    if snap.playing_page_open {
        let pm = snap.playing_music_entity.clone();
        return div().size_full().child(pm).into_any_element();
    }

    if let Some(tool) = snap.active_tool {
        let el: AnyElement = match tool {
            TitleBarTool::Dsp => render_dsp_workspace(&snap.dsp_workspace, eq),
            TitleBarTool::Appearance => render_appearance_workspace(&snap.appearance_workspace, eq),
            TitleBarTool::Settings => render_settings_workspace(&snap.settings_workspace, eq),
            TitleBarTool::Zones => render_zones_view(&snap.zones, eq, geom),
            TitleBarTool::Plugins => render_plugins_view(&snap.plugins, eq, geom),
        };
        return el;
    }

    match snap.active_page_id.as_str() {
        "streaming-home" | "discover" | "library" | "cloud" | "search" => {
            render_streaming_view(&snap.streaming, eq, geom)
        }
        "login" => render_login_view(&snap.login, eq, geom),
        "radio" => render_radio_view(&snap.radio_podcast, eq, geom),
        "network" => render_network_view(&snap.network_sources, eq, geom),
        "zones" => render_zones_view(&snap.zones, eq, geom),
        "plugins" => render_plugins_view(&snap.plugins, eq, geom),
        "rhine-archive" => render_rhine_view(&snap.rhine_archive, eq, geom),
        _ => div()
            .size_full()
            .child(snap.local_pages_entity.clone())
            .into_any_element(),
    }
}

fn render_dsp_workspace(model: &DspWorkspaceModel, eq: SharedEventQueue) -> AnyElement {
    let q_tab = eq.clone();
    let q_dsp = eq.clone();
    let q_eq = eq.clone();
    let q_eq_mode = eq.clone();
    let q_eq_preamp = eq.clone();
    let q_band = eq.clone();
    let q_band_upd = eq.clone();
    let q_pre = eq.clone();
    let q_node = eq.clone();
    let q_node_tog = eq.clone();
    let q_node_move = eq.clone();
    let q_node_add = eq.clone();
    let q_node_rem = eq.clone();
    let q_opra_q = eq.clone();
    let q_opra_a = eq.clone();
    let q_apply = eq.clone();
    let actions = DspWorkspaceActions {
        on_select_tab: Some(std::rc::Rc::new(move |tab, _, _| {
            push_event(&q_tab, AppEvent::DspSelectTab(tab));
        })),
        on_toggle_dsp: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_dsp, AppEvent::DspToggleEnabled(en));
        })),
        on_toggle_eq: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_eq, AppEvent::DspToggleEq(en));
        })),
        on_set_eq_mode: Some(std::rc::Rc::new(move |mode, _, _| {
            push_event(&q_eq_mode, AppEvent::DspSetEqMode(mode));
        })),
        on_set_eq_preamp: Some(std::rc::Rc::new(move |db, _, _| {
            push_event(&q_eq_preamp, AppEvent::DspSetEqPreamp(db));
        })),
        on_select_eq_band: Some(std::rc::Rc::new(move |idx, _, _| {
            push_event(&q_band, AppEvent::DspSelectBand(idx));
        })),
        on_update_eq_band: Some(std::rc::Rc::new(move |idx, band, _, _| {
            push_event(&q_band_upd, AppEvent::DspUpdateEqBand(idx, band));
        })),
        on_apply_eq_preset: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_pre, AppEvent::DspApplyPreset(id));
        })),
        on_select_node: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_node, AppEvent::DspSelectNode(id));
        })),
        on_toggle_node: Some(std::rc::Rc::new(move |id, en, _, _| {
            push_event(&q_node_tog, AppEvent::DspToggleNode(id, en));
        })),
        on_move_node: Some(std::rc::Rc::new(move |from, to, _, _| {
            push_event(&q_node_move, AppEvent::DspMoveNode(from, to));
        })),
        on_add_node: Some(std::rc::Rc::new(move |kind, _, _| {
            push_event(&q_node_add, AppEvent::DspAddNode(kind));
        })),
        on_remove_node: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_node_rem, AppEvent::DspRemoveNode(id));
        })),
        on_search_opra: Some(std::rc::Rc::new(move |q, _, _| {
            push_event(&q_opra_q, AppEvent::DspSearchOpra(q));
        })),
        on_apply_opra: Some(std::rc::Rc::new(move |id, _, _| {
            push_event(&q_opra_a, AppEvent::DspApplyOpra(id));
        })),
        on_apply: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_apply, AppEvent::DspApply);
        })),
        ..Default::default()
    };
    let _curve_smoke = compute_composite_response(
        &model.eq_bands,
        model.eq_preamp_db,
        model.eq_mode,
        model.eq_sample_rate_hz,
        32,
    );
    AudioWorkspaceView::new("dsp-workspace", model.clone())
        .actions(actions)
        .size_full()
        .into_any_element()
}

fn render_appearance_workspace(
    model: &AppearanceWorkspaceModel,
    eq: SharedEventQueue,
) -> AnyElement {
    let q_tab = eq.clone();
    let q_tone = eq.clone();
    let q_pre = eq.clone();
    let q_part = eq.clone();
    let q_dom = eq.clone();
    let q_cov = eq.clone();
    let q_cam = eq.clone();
    let q_undo = eq.clone();
    let q_redo = eq.clone();
    let q_save = eq.clone();
    let actions = AppearanceWorkspaceActions {
        on_select_tab: Some(std::rc::Rc::new(move |tab, _, _| {
            push_event(&q_tab, AppEvent::AppearanceTab(tab));
        })),
        on_set_tone: Some(std::rc::Rc::new(move |t, _, _| {
            push_event(&q_tone, AppEvent::AppearanceTone(t));
        })),
        on_select_preset: Some(std::rc::Rc::new(move |p, _, _| {
            push_event(&q_pre, AppEvent::AppearancePreset(p));
        })),
        on_select_part: Some(std::rc::Rc::new(move |part, _, _| {
            push_event(&q_part, AppEvent::AppearancePart(part));
        })),
        on_select_domain: Some(std::rc::Rc::new(move |dom, _, _| {
            push_event(&q_dom, AppEvent::AppearanceDomain(dom));
        })),
        on_toggle_cover_accent: Some(std::rc::Rc::new(move |en, _, _| {
            push_event(&q_cov, AppEvent::AppearanceCoverAccent(en));
        })),
        on_update_camera: Some(std::rc::Rc::new(move |cam, _, _| {
            push_event(&q_cam, AppEvent::AppearanceCamera(cam));
        })),
        on_undo: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_undo, AppEvent::AppearanceUndo);
        })),
        on_redo: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_redo, AppEvent::AppearanceRedo);
        })),
        on_save: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_save, AppEvent::AppearanceSave);
        })),
        ..Default::default()
    };
    AppearancePageView::new("appearance-workspace", model.clone())
        .actions(actions)
        .size_full()
        .into_any_element()
}

fn render_settings_workspace(model: &SettingsPageModel, eq: SharedEventQueue) -> AnyElement {
    let q_sec = eq.clone();
    let q_search = eq.clone();
    let q_bool = eq.clone();
    let q_dsp = eq.clone();
    let actions = SettingsPageActions {
        on_select_section: Some(std::rc::Rc::new(move |sec, _, _, _| {
            push_event(&q_sec, AppEvent::SettingsSection(sec));
        })),
        on_search_change: Some(std::rc::Rc::new(move |s, _, _| {
            push_event(&q_search, AppEvent::SettingsSearch(s));
        })),
        on_toggle_bool: Some(std::rc::Rc::new(move |k, v, _, _| {
            push_event(&q_bool, AppEvent::SettingsToggleBool(k, v));
        })),
        on_open_dsp_rack: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_dsp, AppEvent::OpenDspTool);
        })),
        ..Default::default()
    };
    SettingsPageView::new("settings-workspace", model.clone())
        .actions(actions)
        .size_full()
        .into_any_element()
}

fn wrap_hub_scrollable(el: AnyElement, geom: &ResolvedShellGeometry) -> AnyElement {
    div()
        .id("hub-scroll-pane")
        .size_full()
        .overflow_y_scroll()
        .px(px(24.0))
        .pt(px(16.0))
        .pb(px(geom.player_bar.bottom_clearance_px.max(96.0)))
        .child(el)
        .into_any_element()
}

fn render_streaming_view(
    model: &StreamingPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = StreamingPageView::new(
        model.clone(),
        StreamingActions::with_handler(move |a| push_event(&eq, AppEvent::Streaming(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn render_login_view(
    model: &LoginPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = LoginPageView::new(
        model.clone(),
        LoginActions::with_handler(move |a| push_event(&eq, AppEvent::Login(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn render_radio_view(
    model: &RadioPodcastPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = RadioPodcastPageView::new(
        model.clone(),
        RadioPodcastActions::with_handler(move |a| {
            push_event(&eq, AppEvent::RadioPodcast(a.clone()))
        }),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn render_network_view(
    model: &NetworkSourcesPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = NetworkSourcesPageView::new(
        model.clone(),
        NetworkSourcesActions::with_handler(move |a| push_event(&eq, AppEvent::Network(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn render_zones_view(
    model: &ZonesPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = ZonesPageView::new(
        model.clone(),
        ZonesActions::with_handler(move |a| push_event(&eq, AppEvent::Zones(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn render_plugins_view(
    model: &PluginPageModel,
    eq: SharedEventQueue,
    _geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = PluginPageView::new(
        model.clone(),
        PluginActions::with_handler(move |a| push_event(&eq, AppEvent::Plugin(a.clone()))),
    );
    div().size_full().child(view).into_any_element()
}

fn render_rhine_view(
    model: &RhineLabArchiveModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = RhineLabArchiveView::new(
        model.clone(),
        RhineLabActions::with_handler(move |a| push_event(&eq, AppEvent::Rhine(a.clone()))),
    );
    wrap_hub_scrollable(view.into_any_element(), geom)
}

fn page_title_for_id(page_id: &str) -> &'static str {
    match page_id {
        "local-home" | "home" => "主页",
        "allSongs" => "所有歌曲",
        "albums" => "专辑",
        "artists" => "艺人",
        "playlists" => "歌单",
        "folders" => "文件夹",
        "genres" => "流派",
        "recent" => "最近播放",
        "analytics" => "听歌报告",
        "streaming-home" => "发现首页",
        "discover" => "发现音乐",
        "library" => "在线曲库",
        "cloud" => "音乐云盘",
        "search" => "统一搜索",
        "radio" => "电台与播客",
        "network" => "网络源",
        "zones" => "音频区域",
        "plugins" => "扩展中心",
        "login" => "账号中心",
        "rhine-archive" => "Rhine Lab 档案室",
        _ => "Twilight Echo",
    }
}

fn resolve_production_dirs() -> (PathBuf, PathBuf) {
    let local_app = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("TwilightEchoGPUI");
    (local_app.join("data"), local_app.join("cache"))
}

fn load_initial_live_tracks(rt: &TwilightRuntime) -> Vec<TrackRecord> {
    let Ok(snap) = query_window_snapshot(rt.app().db(), &LibraryQuery::default()) else {
        return Vec::new();
    };
    let reader = LibraryPagedReader::new(8);
    reader
        .hydrate_window(rt.app().db(), &snap, 0, 500)
        .map(|page| page.items)
        .unwrap_or_default()
}

fn hydrate_bundle_from_live_runtime(
    rt: &TwilightRuntime,
    live_tracks: &[TrackRecord],
    bundle: &mut SeededStateBundle,
) {
    let cache_cover = rt.app().paths().cover_cache_dir.clone();
    let legacy_cov = rt
        .app()
        .paths()
        .legacy_userdata_dir
        .as_ref()
        .map(|d| d.join("music-cache").join("cover-cache"));

    let resolve_cover = |cover_ref: Option<&str>| -> Option<String> {
        let r = cover_ref?;
        let cleaned = r.strip_prefix("cover://").unwrap_or(r);
        let p1 = cache_cover.join(cleaned);
        if p1.is_file() {
            return Some(path_to_file_uri(&p1));
        }
        if let Some(leg) = &legacy_cov {
            let p2 = leg.join(cleaned);
            if p2.is_file() {
                return Some(path_to_file_uri(&p2));
            }
        }
        None
    };

    let items: Vec<LibraryTrackItem> = live_tracks
        .iter()
        .map(|tr| LibraryTrackItem {
            id: tr.id.clone(),
            title: tr.title.clone(),
            artist: tr.artist.clone(),
            album: tr.album.clone(),
            duration_sec: tr.duration,
            cover_url: resolve_cover(tr.cover_ref.as_deref()),
            explicit: false,
            rating: tr.rating_steps.unwrap_or(0).clamp(0, 5) as u8,
            format_badge: if tr.codec.is_empty() {
                "AUDIO".into()
            } else {
                tr.codec.to_ascii_uppercase()
            },
            version_label: (!tr.recording_version_hint.is_empty())
                .then(|| tr.recording_version_hint.clone()),
        })
        .collect();

    if !items.is_empty() {
        bundle.local_pages.total_library_tracks = items.len();
        bundle.local_pages.tracks = items.clone();
        bundle.local_pages.recent_tracks = items.iter().take(24).cloned().collect();

        let mut seen_albums = BTreeSet::new();
        let mut albums = Vec::new();
        let mut seen_artists = BTreeSet::new();
        let mut artists = Vec::new();
        for item in &items {
            if !item.album.is_empty() && seen_albums.insert(item.album.clone()) {
                albums.push(AlbumSummaryItem {
                    id: item.album.clone(),
                    title: item.album.clone(),
                    artist: item.artist.clone(),
                    release_date: None,
                    track_count: 1,
                    cover_url: item.cover_url.clone(),
                    genre: None,
                    rating: item.rating,
                });
            }
            if !item.artist.is_empty() && seen_artists.insert(item.artist.clone()) {
                artists.push(ArtistProfileModel {
                    id: item.artist.clone(),
                    name: item.artist.clone(),
                    aliases: Vec::new(),
                    bio: "本地音乐库同步艺术家".into(),
                    cover_url: item.cover_url.clone(),
                    album_count: 1,
                    track_count: 1,
                });
            }
        }
        if !albums.is_empty() {
            bundle.local_pages.albums = albums;
        }
        if !artists.is_empty() {
            bundle.local_pages.artists = artists;
        }

        if let Some(first) = items.first() {
            bundle.local_pages.active_track_id = Some(first.id.clone());
            bundle.shell_playback.track_id = Some(first.id.clone());
            bundle.shell_playback.title = first.title.clone();
            bundle.shell_playback.artist = first.artist.clone();
            bundle.shell_playback.album = first.album.clone();
            bundle.shell_playback.cover_url = first.cover_url.clone();
            bundle.shell_playback.duration_sec = first.duration_sec.max(1.0);
            bundle.shell_playback.position_sec = 0.0;
            bundle.shell_playback.is_playing = false;
            bundle.shell_playback.spectrum = compute_synthetic_visualizer(0.0).spectrum_bins;
            bundle.playing_music.track_title = first.title.clone();
            bundle.playing_music.track_artist = first.artist.clone();
            bundle.playing_music.track_album = first.album.clone();
            bundle.playing_music.cover_url = first.cover_url.clone();
            bundle.playing_music.duration_sec = first.duration_sec.max(1.0);
            bundle.playing_music.position_sec = 0.0;
            bundle.playing_music.is_playing = false;
        }

        bundle.shell_queue.rows = items
            .iter()
            .take(200)
            .enumerate()
            .map(|(i, t)| QueueRowViewModel {
                index: i,
                track_id: t.id.clone(),
                queue_entry_id: format!("live-q-{i}"),
                title: t.title.clone(),
                artist: t.artist.clone(),
                cover_url: t.cover_url.clone(),
            })
            .collect();
        bundle.shell_queue.total = bundle.shell_queue.rows.len();
        bundle.shell_queue.current_index = (!bundle.shell_queue.rows.is_empty()).then_some(0);
    }
}

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
