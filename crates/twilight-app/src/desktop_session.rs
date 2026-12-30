//! Application lifetime owner. Windows may be unloaded; Core and transport keep their owners.

use crate::app_controller::{
    AppEvent, CompanionWindows, SharedEventQueue, TwilightDesktopApp,
    main_window_options, now_epoch_ms, resolve_production_paths,
};
use crate::app_controller::saved_main_window::{self,SavedWindow};
use gpui::{
    App, AppContext, Context, Entity, Global, WindowHandle,
};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use twilight_core::{
    hub::provider_downloads::CoreDownloadTask,
    settings::GlobalShortcutSettings,
    tae::Engine,
};
use twilight_core::{
    AfterglowAutoEntry, CloseWindowBehavior, PlaybackOrderMode, PlaybackTransportState,
    ScanJobState, TwilightRuntime, TwilightRuntimeConfig,
    hub::provider_downloads::ProviderDownloadStatus,
};
use twilight_shell::title_bar::TitleBarTool;
use twilight_win32::{
    afterglow::{
        AFTERGLOW_RESTORE_ACCELERATORS, AfterglowEntryMode,
        AfterglowModePhase, register_afterglow_restore_fallback_hotkey,
    },
    discord::{DiscordActivityData, DiscordRpcClient, DiscordRpcStatus},
    hotkeys::{
        GlobalHotkeyManager, GlobalShortcutBindings, PlayerShortcutAction,
        ShortcutRegistrationStatus, build_player_shortcut_definitions,
    },
    notifications::{ToastNotificationRequest, show_toast_with_tray_fallback},
    smtc::{SmtcButton, SmtcEvent, SmtcRepeatMode, SmtcUpdate, WindowsSmtcService},
    taskbar::{
        TaskbarEvent, TaskbarProgressState, ThumbbarCommand,
    },
    tray::{SystemTrayHost, TrayEvent, TrayMenuState, TrayPlayMode},
    updater::{
        AppUpdateChannel, AppUpdateManager, AppUpdateProgressPhase, AppUpdateReleaseClient,
        AppUpdateSnapshot, DownloadOptions,
    },
    window_ops::{
        AssociatedFileEntry, SingleInstanceServer, extract_associated_file_paths,
    },
};
#[cfg(windows)]
use twilight_win32::{afterglow::{AfterglowAnchorWindow, AnchorWindowEvent},app_identity::{WINDOWS_APP_USER_MODEL_ID, ensure_windows_shell_identity, set_window_aumid}, taskbar::{TaskbarThumbbar, TaskbarWindowHook, is_system_integrated_ui_dark}};
#[cfg(windows)]
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW,
        SetForegroundWindow, ShowWindow,
    },
};

#[path = "detached_lyrics.rs"]
mod detached_lyrics;
mod playback_poll;
use playback_poll::{PlaybackPoll, Presence};

#[derive(Debug, Clone)]
pub enum SessionCommand {
    CloseMain,
    CloseMini,
    EnterMiniPlayer,
    ReturnFromMini,
    EnterAfterglow(AfterglowEntryMode),
    Restore,
    Quit,
    QuitFinished(Result<(), String>),
    Error(String),
    Initialized(Result<(), String>),
    RetryRuntime,
    DesktopLyricsChanged,
    DetachedLyrics { token: u64, occurrence: String, result: Result<Box<twilight_core::ResolvedTrackLyricsSession>, String> },
    SetDiscordRpcEnabled(bool),
    SetTelemetryEnabled(bool),
    CheckAppUpdate { manual: bool },
    DownloadAppUpdate,
    PauseAppUpdateDownload,
    CancelAppUpdateDownload,
    InstallAppUpdate,
    SetAppUpdatePreferences {
        auto_check: Option<bool>,
        channel: Option<AppUpdateChannel>,
        check_interval_hours: Option<u32>,
    },
    DismissAppUpdate { skip: bool },
    NotifyToast {
        title: String,
        body: String,
        silent: bool,
        require_unfocused: bool,
    },
    SetLoudnessProgress(Option<(usize, usize)>),
}

#[derive(Clone)]
pub struct SessionContext {
    ready: Arc<std::sync::atomic::AtomicBool>,
    startup_claimed: Arc<std::sync::atomic::AtomicBool>,
    pub runtime: Option<Arc<TwilightRuntime>>,
    pub events: SharedEventQueue,
    pub(crate) audio_lane: Arc<crate::app_controller::audio_commands::AudioLane>,
    commands: Arc<Mutex<Vec<SessionCommand>>>,
    pub startup_error: Option<String>,
    discord_status: Arc<Mutex<DiscordRpcStatus>>,
    update_snapshot: Arc<Mutex<AppUpdateSnapshot>>,
    hotkey_statuses: Arc<Mutex<Vec<ShortcutRegistrationStatus>>>,
    pub debug_session: Arc<crate::debug_session_controller::DebugSessionHost>,
    pub telemetry: Arc<twilight_core::telemetry::TelemetryClient>,
}
impl Global for SessionContext {}

impl SessionContext {
    pub(crate) fn new(
        runtime: Option<Arc<TwilightRuntime>>,
        startup_error: Option<String>,
        initial_update_snapshot: AppUpdateSnapshot,
    ) -> Self {
        let data_dir = runtime
            .as_ref()
            .map(|rt| rt.app().paths().data_dir.clone())
            .unwrap_or_else(|| std::env::temp_dir().join("twilight-gpui-session"));
        let debug_session = Arc::new(
            crate::debug_session_controller::DebugSessionHost::disabled(&data_dir),
        );
        let telemetry = Arc::new(twilight_core::telemetry::TelemetryClient::new(
            twilight_core::telemetry::TelemetryClientOptions::desktop_default(
                data_dir.join("telemetry"),
                false,
                None,
            ),
        ));
        Self::new_with_diagnostics(
            runtime,
            startup_error,
            initial_update_snapshot,
            debug_session,
            telemetry,
        )
    }

    pub(crate) fn new_with_diagnostics(
        runtime: Option<Arc<TwilightRuntime>>,
        startup_error: Option<String>,
        initial_update_snapshot: AppUpdateSnapshot,
        debug_session: Arc<crate::debug_session_controller::DebugSessionHost>,
        telemetry: Arc<twilight_core::telemetry::TelemetryClient>,
    ) -> Self {
        Self {
            ready: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            startup_claimed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            runtime,
            events: Arc::default(),
            audio_lane: Arc::default(),
            commands: Arc::new(Mutex::new(Vec::new())),
            startup_error,
            discord_status: Arc::new(Mutex::new(DiscordRpcStatus {
                enabled: false,
                connected: false,
                last_error: None,
            })),
            update_snapshot: Arc::new(Mutex::new(initial_update_snapshot)),
            hotkey_statuses: Arc::new(Mutex::new(Vec::new())),
            debug_session,
            telemetry,
        }
    }
    /// The provider-only acceptance probe initializes and activates its registry before
    /// constructing any windows. It deliberately has no audio endpoint or session worker.
    #[cfg(any(feature="official-provider-tests",feature="visual-tests"))]
    pub(crate) fn publish_initialized_registry(&self,cx:&mut App) {
        self.ready.store(true,std::sync::atomic::Ordering::Release);
        self.publish(cx)
    }
    pub(crate) fn publish(&self,cx:&mut App){
        if let Some(rt) = &self.runtime {
            crate::localization::apply_locale(rt.app().resolved_locale(), cx);
        }
        if let Some(rt)=&self.runtime{let art=rt.artwork().clone();cx.set_global(twilight_ui::PublicCoverDisplay(Arc::new(move|id,edge|art.observe(id,if edge<=64.{twilight_core::ArtworkSize::Row}else if edge<=256.{twilight_core::ArtworkSize::Grid}else if edge<=500.{twilight_core::ArtworkSize::Full}else{twilight_core::ArtworkSize::Scene}))))}
        cx.set_global(self.clone())
    }
    pub(crate) fn audio_command_errors(&self) -> Arc<Mutex<Vec<SessionCommand>>> {
        self.commands.clone()
    }

    pub fn send(&self, command: SessionCommand) {
        self.commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(command);
    }
    pub(crate) fn claim_startup_experience(&self)->bool {
        !self.startup_claimed.swap(true,std::sync::atomic::Ordering::AcqRel)
    }
    #[cfg(feature = "visual-tests")]
    pub(crate) fn take_probe_commands(&self) -> Vec<SessionCommand> {
        std::mem::take(&mut *self.commands.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn ui(&self, event: AppEvent) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event);
    }
    fn set_discord_status(&self, status: DiscordRpcStatus) {
        *self.discord_status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }
    fn set_update_snapshot(&self, snapshot: AppUpdateSnapshot) {
        *self
            .update_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = snapshot;
    }
    fn set_hotkey_statuses(&self, statuses: Vec<ShortcutRegistrationStatus>) {
        *self
            .hotkey_statuses
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = statuses;
    }
}

struct SessionOwner(Entity<DesktopSession>);
impl Global for SessionOwner {}

/// Browse and account data require initialized plugins, not a working audio endpoint.
pub(super) fn provider_registry_ready(cx:&App)->bool {
    cx.try_global::<SessionContext>().is_none_or(|s|s.ready.load(std::sync::atomic::Ordering::Acquire))
}
pub fn ready(cx: &App) -> bool {
    cx.try_global::<SessionContext>().is_some_and(|context| {
        context.ready.load(std::sync::atomic::Ordering::Acquire)
            && context
                .runtime
                .as_ref()
                .is_some_and(|r| r.app().playback().native().is_some())
    })
}

pub fn discord_status(cx: &App) -> DiscordRpcStatus {
    cx.try_global::<SessionContext>()
        .map(|ctx| {
            ctx.discord_status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
        .unwrap_or(DiscordRpcStatus {
            enabled: false,
            connected: false,
            last_error: None,
        })
}

pub fn update_snapshot(cx: &App) -> AppUpdateSnapshot {
    cx.try_global::<SessionContext>()
        .map(|ctx| {
            ctx.update_snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
        .unwrap_or_default()
}

pub fn hotkey_statuses(cx: &App) -> Vec<ShortcutRegistrationStatus> {
    cx.try_global::<SessionContext>()
        .map(|ctx| {
            ctx.hotkey_statuses
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
        .unwrap_or_default()
}

pub fn request(cx: &App, command: SessionCommand) {
    if let Some(context) = cx.try_global::<SessionContext>() {
        context.send(command);
    }
}

fn desktop_runtime_config(paths: twilight_core::AppCorePaths, engine: Option<Arc<Engine>>) -> TwilightRuntimeConfig {
    let mut config = TwilightRuntimeConfig::new(paths, engine);
    if twilight_win32::provider_sign_in::available(){
        config.official_sign_in=Some(twilight_win32::provider_sign_in::open);
    }
    // Portable packages set PROFILE too. Only isolated network tests request loopback.
    if std::env::var("TWILIGHT_GPUI_TEST_LOOPBACK").as_deref() == Ok("1") {
        config.desktop_remote_bind_ip = std::net::Ipv4Addr::LOCALHOST.into();
    }
    if std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
        && std::env::var("TWILIGHT_GPUI_TEST_ZONE_OUTPUT").as_deref() == Ok("memory")
    {
        #[cfg(feature = "visual-tests")]
        { config.zone_receiver_factory = Some(Arc::new(crate::app_controller::zone_lifecycle_probe::memory_output)); }
        #[cfg(not(feature = "visual-tests"))]
        { config.zone_receiver_factory = Some(Arc::new(|_| Err(twilight_core::twilight_bridge::BridgeError::InvalidArgument("内存测试接收端需要 visual-tests 构建".into())))); }
    }
    config
}

#[cfg(test)]
#[test]
fn portable_profile_keeps_lan_binding() {
    // Run with process-local environment so concurrent tests keep their own profiles.
    const EXPECT: &str = "TWILIGHT_TEST_EXPECT_BIND_IP";
    if let Ok(expected) = std::env::var(EXPECT) {
        assert_eq!(desktop_runtime_config(resolve_production_paths().unwrap(), None).desktop_remote_bind_ip.to_string(), expected);
        return;
    }
    let profile = tempfile::tempdir().unwrap();
    for (loopback, expected) in [("0", "0.0.0.0"), ("1", "127.0.0.1")] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("portable_profile_keeps_lan_binding")
            .env("TWILIGHT_GPUI_PROFILE", profile.path())
            .env("TWILIGHT_GPUI_TEST_LOOPBACK", loopback)
            .env(EXPECT, expected)
            .status()
            .unwrap();
        assert!(status.success());
    }
}

fn build_app_update_manager(data: &Path) -> anyhow::Result<Arc<AppUpdateManager>> {
    // Do not reuse the previous mixed-product cache: its ready installer may be Electron.
    let updates_dir=data.join("gpui-updates");
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    };
    let client = AppUpdateReleaseClient::github_default()?.for_gpui_desktop();
    twilight_win32::updater::initialize_gpui_update_preferences(data,&updates_dir)?;
    Ok(Arc::new(AppUpdateManager::new(
        updates_dir,
        env!("CARGO_PKG_VERSION"),
        arch,
        client,
        DownloadOptions::default(),
    )?))
}

pub fn install(cx: &mut App) -> anyhow::Result<()> {
    install_with_launch_args(cx, Vec::new(), None)
}

pub fn install_with_launch_args(
    cx: &mut App,
    initial_files: Vec<AssociatedFileEntry>,
    single_instance: Option<SingleInstanceServer>,
) -> anyhow::Result<()> {
    cx.set_quit_mode(gpui::QuitMode::Explicit);
    let paths = resolve_production_paths()?;
    let data_dir = &paths.data_dir;
    let debug_session = Arc::new(crate::debug_session_controller::DebugSessionHost::boot(&data_dir));
    let mut startup_error = None;
    let engine = match Engine::new() {
        Ok(engine) => Some(Arc::new(engine)),
        Err(error) => {
            startup_error = Some(format!("音频引擎不可用：{error}"));
            None
        }
    };
    let runtime = match TwilightRuntime::new(desktop_runtime_config(paths.clone(), engine)) {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            startup_error = Some(format!("启动失败：{error}"));
            None
        }
    };
    let telemetry_enabled = if let Some(runtime) = &runtime {
        debug_session.attach_runtime(runtime);
        runtime.app().settings().snapshot().telemetry_enabled
    } else {
        true
    };
    let telemetry_transport: twilight_core::telemetry::TelemetryTransport =
        Arc::new(|url, body, timeout| {
            Box::pin(async move { twilight_win32::telemetry_http_post(&url, &body, timeout).await })
        });
    let telemetry = Arc::new(twilight_core::telemetry::TelemetryClient::new(
        twilight_core::telemetry::TelemetryClientOptions::desktop_default(
            data_dir.join("telemetry"),
            telemetry_enabled,
            Some(telemetry_transport),
        ),
    ));
    if telemetry_enabled {
        telemetry.start();
    }
    if let Some(runtime) = &runtime {
        if let Err(e)=crate::app_controller::activate_eq_desktop(runtime.app()){ startup_error=Some(format!("启动均衡器补偿失败：{e}")); }
        crate::localization::initialize_host_locale(runtime.app());
        let settings = runtime.app().settings().snapshot();
        let data_dir = &runtime.app().paths().data_dir;
        let _ = crate::app_controller::appearance_controller::register_user_theme_fonts(data_dir, cx);
        let library = crate::app_controller::appearance_controller::load_theme_library(data_dir);
        let workshop = crate::app_controller::appearance_controller::load_selected_workshop(
            data_dir, &settings.active_theme,
        );
        let user_profile = match &settings.active_theme {
            twilight_theme::ThemeSelection::User { id } => {
                library.profiles.into_iter().find(|p| &p.id == id)
            }
            _ => None,
        };
        let timed_override = user_profile
            .as_ref()
            .or_else(|| match &settings.active_theme {
                twilight_theme::ThemeSelection::Builtin { id } => {
                    twilight_theme::get_built_in_theme_preset(id.as_str())
                }
                _ => None,
            })
            .and_then(|p| {
                crate::app_controller::appearance_controller::current_timed_tone_override(
                    &p.modes,
                    p.tone_schedule,
                )
            });
        let mut theme = twilight_ui::ActiveThemeState::new(
            settings.active_theme,
            user_profile,
            settings.theme,
            #[cfg(windows)]
            is_system_integrated_ui_dark(),
            #[cfg(unix)]
            matches!(cx.window_appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark),
            settings.liquid_glass,
            settings.appearance_layers,
            None,
        );
        theme.timed_tone_override = timed_override;
        theme.surface_material = settings.surface_material;
        theme.card_appearance = settings.card_appearance;
        theme.app_background = settings.app_background;
        theme.now_playing_background = match settings.now_playing_background {
            twilight_core::NowPlayingBackground::Fluid => "fluid".into(),
            twilight_core::NowPlayingBackground::Blur => "blur".into(),
            twilight_core::NowPlayingBackground::Solid => "solid".into(),
        };
        theme.now_playing_fluid_speed = settings.now_playing_fluid.speed;
        theme.now_playing_audio_reactive = settings.now_playing_fluid.audio_reactive;
        theme.window_transparency = twilight_ui::theme_cx::WindowTransparencyFx {
            enabled: settings.window_transparency,
            surface_opacity: settings.window_transparency_effect.surface_opacity as f32,
            surface_blur: settings.window_transparency_effect.surface_blur as f32,
            card_opacity: settings.window_transparency_effect.card_opacity as f32,
            card_blur: settings.window_transparency_effect.card_blur as f32,
        };
        theme.set_font_settings(settings.font_family, settings.font_rendering);
        theme.ui_density = match settings.ui_density {
            twilight_core::UiDensity::Compact => twilight_ui::theme_cx::UiDensityMode::Compact,
            twilight_core::UiDensity::Standard => twilight_ui::theme_cx::UiDensityMode::Standard,
            twilight_core::UiDensity::Comfortable => {
                twilight_ui::theme_cx::UiDensityMode::Comfortable
            }
        };
        theme.theme_window_inheritance = settings.theme_window_inheritance;
        theme.preference_accents = Some([settings.light_accent_color, settings.dark_accent_color]);
        theme.workshop_runtime = workshop;
        theme.nova_look = settings.nova_look;
        theme.recompute_for_edition(settings.frontend_edition == twilight_core::FrontendEdition::Classic);
        theme.publish_nova_look();
        cx.set_global(theme);
    }
    // The installer release client only selects Windows .exe artifacts.
    let (updater, initial_update_snapshot) = if cfg!(unix) || crate::portable::is_preview_package() {
        (None, crate::portable::update_status())
    } else {
        match build_app_update_manager(data_dir) {
            Ok(manager) => { let snapshot=manager.snapshot(); (Some(manager),snapshot) }
            Err(error) => {
                tracing::warn!(%error, "could not initialize GPUI updater");
                (None,AppUpdateSnapshot { manual_update_instructions:Some(format!("更新服务暂不可用：{error}。可在发布页查看版本。")),..Default::default() })
            }
        }
    };
    let context = SessionContext::new_with_diagnostics(
        runtime,
        startup_error,
        initial_update_snapshot,
        debug_session,
        telemetry,
    );
    context.publish(cx);
    let owner = cx.new(|_| DesktopSession::new(context, paths, updater, initial_files, single_instance));
    cx.set_global(SessionOwner(owner.clone()));
    owner.update(cx, |session, cx| session.open_main(cx))?;
    owner.update(cx, |session, cx| session.start(cx));
    // Last presentation-window closure is not application exit. Explicit Quit owns persistence.
    cx.on_window_closed(|cx, _| {
        if let Some(owner) = cx.try_global::<SessionOwner>().map(|owner| owner.0.clone()) {
            cx.defer(move |cx| owner.update(cx, |session, cx| session.reconcile_closed_main(cx)));
        }
    })
    .detach();
    Ok(())
}

#[cfg(windows)]
mod tray_panel;

struct DesktopSession {
    context: SessionContext,
    paths: twilight_core::AppCorePaths,
    main: Option<WindowHandle<TwilightDesktopApp>>,
    main_hwnd: Option<isize>,
    checkpoint: Option<SavedWindow>,
    companions: CompanionWindows,
    hidden_unloaded: bool,
    #[cfg(windows)]
    anchor: Option<AfterglowAnchorWindow>,
    anchor_has_taskbar: bool,
    phase: AfterglowModePhase,
    restore_accelerator: Option<String>,
    #[cfg(target_os = "linux")]
    pending_portal_entry: Option<AfterglowEntryMode>,
    restore_hotkeys: GlobalHotkeyManager,
    hotkeys: GlobalHotkeyManager,
    media_hotkeys: GlobalHotkeyManager,
    media_fallback: bool,
    hotkey_settings: Option<(bool, GlobalShortcutSettings, BTreeMap<String, bool>)>,
    #[cfg(windows)]
    taskbar: Option<TaskbarThumbbar>,
    #[cfg(windows)]
    taskbar_hook: Option<TaskbarWindowHook>,
    tray: SystemTrayHost,
    #[cfg(windows)]
    tray_panel: Option<WindowHandle<tray_panel::Panel>>,
    smtc: WindowsSmtcService,
    smtc_enabled: bool,
    playback_poll: PlaybackPoll,
    hidden_since: Option<Instant>,
    empty_windows_since: Option<Instant>,
    was_minimized: bool,
    quitting: bool,
    shutdown_complete: bool,
    ready: bool,
    initialization: Option<tokio::task::JoinHandle<()>>,
    playback_tick: Option<tokio::task::JoinHandle<()>>,
    retiring_audio_presentation: Vec<tokio::task::JoinHandle<()>>,
    detached_lyrics: detached_lyrics::Pending,
    last_error: Option<String>,
    audit_path: Option<PathBuf>,
    discord: Arc<DiscordRpcClient>,
    discord_enabled: bool,
    updater: Option<Arc<AppUpdateManager>>,
    update_auto_task: Option<tokio::task::JoinHandle<()>>,
    debug_evidence_task: Option<tokio::task::JoinHandle<()>>,
    telemetry_task: Option<tokio::task::JoinHandle<()>>,
    single_instance: Option<SingleInstanceServer>,
    pending_launch_files: Vec<AssociatedFileEntry>,
    loudness_progress: Option<(usize, usize)>,
    last_scan_state: Option<(u64, ScanJobState)>,
    seen_download_terminals: HashSet<String>,
    download_revision: Option<u64>,
    download_progress: Option<TaskbarProgress>,
    last_update_notice_id: Option<String>,
}

impl DesktopSession {
    fn new(
        context: SessionContext,
        paths: twilight_core::AppCorePaths,
        updater: Option<Arc<AppUpdateManager>>,
        initial_files: Vec<AssociatedFileEntry>,
        single_instance: Option<SingleInstanceServer>,
    ) -> Self {
        let tray = SystemTrayHost::new();
        if !initial_files.is_empty(){context.claim_startup_experience();}
        let startup = tray.start(None, TrayMenuState {
            locale: twilight_win32::locale::active_locale(),
            ..Default::default()
        });
        let mut error = context.startup_error.clone();
        if let Err(failure) = startup {
            error = Some(format!("托盘启动失败：{failure}"));
        }
        let checkpoint_path = paths.data_dir.join("window-state.json");
        let checkpoint =
            match twilight_core::twilight_media::atomic_json::load_json_file_with_backup(
                &checkpoint_path,
                twilight_core::twilight_media::atomic_json::JsonFileOptions {
                    label: "窗口状态",
                    max_bytes: 65536,
                },
                |state: &SavedWindow| state.valid(),
            ) {
                Ok(twilight_core::twilight_media::atomic_json::JsonFileLoadResult::Loaded(
                    value,
                ))
                | Ok(twilight_core::twilight_media::atomic_json::JsonFileLoadResult::Recovered {
                    value,
                    ..
                }) => Some(value),
                Ok(_) => None,
                Err(failure) => {
                    error = Some(failure.to_string());
                    None
                }
            };
        Self {
            context,
            paths,
            main: None,
            main_hwnd: None,
            checkpoint,
            companions: CompanionWindows::default(),
            hidden_unloaded: false,
            #[cfg(windows)]
            anchor: None,
            anchor_has_taskbar: false,
            phase: AfterglowModePhase::Inactive,
            restore_accelerator: None,
            #[cfg(target_os = "linux")]
            pending_portal_entry: None,
            restore_hotkeys: GlobalHotkeyManager::new(),
            hotkeys: GlobalHotkeyManager::new(),
            media_hotkeys: GlobalHotkeyManager::new(),
            media_fallback: false,
            hotkey_settings: None,
            #[cfg(windows)]
            taskbar: TaskbarThumbbar::new(None).ok(),
            #[cfg(windows)]
            taskbar_hook: None,
            tray,
            #[cfg(windows)]
            tray_panel: None,
            smtc: WindowsSmtcService::with_default_identity(),
            smtc_enabled: false,
            playback_poll: PlaybackPoll::default(),
            hidden_since: None,
            empty_windows_since: None,
            was_minimized: false,
            quitting: false,
            shutdown_complete: false,
            ready: false,
            initialization: None,
            playback_tick: None,
            retiring_audio_presentation: Vec::new(),
            detached_lyrics: Default::default(),
            last_error: error,
            audit_path: std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE")
                .filter(|_| std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some())
                .map(|path| PathBuf::from(path).with_extension("session.json")),
            discord: Arc::new(DiscordRpcClient::with_default_client()),
            discord_enabled: false,
            updater,
            update_auto_task: None,
            debug_evidence_task: None,
            telemetry_task: None,
            single_instance,
            pending_launch_files: initial_files,
            loudness_progress: None,
            last_scan_state: None,
            seen_download_terminals: HashSet::new(),
            download_revision: None,
            download_progress: None,
            last_update_notice_id: None,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let tokio_handle = gpui_tokio::Tokio::handle(cx);
        #[cfg(target_os = "linux")]
        for manager in [&self.hotkeys, &self.restore_hotkeys, &self.media_hotkeys] {
            manager.set_portal_runtime(tokio_handle.clone());
        }
        self.discord.spawn_supervisor(&tokio_handle);
        #[cfg(windows)]
        if std::env::var_os("TWILIGHT_GPUI_PROFILE").is_none() {
            std::thread::Builder::new()
                .name("twilight-shell-identity".into())
                .spawn(|| {
                    let packaged = std::env::current_exe()
                        .ok()
                        .and_then(|p| {
                            p.parent().map(|d| {
                                d.join("resources").is_dir()
                                    && !d
                                        .to_string_lossy()
                                        .to_ascii_lowercase()
                                        .contains("\\target\\")
                            })
                        })
                        .unwrap_or(false);
                    let app_path = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                        .unwrap_or_else(|| PathBuf::from("."));
                    let res = ensure_windows_shell_identity(&app_path, packaged);
                    if !res.ok
                        && let Some(err) = res.error
                    {
                        tracing::debug!(error = %err, "windows shell identity registration skipped");
                    }
                })
                .ok();
        }
        if let Some(updater) = self.updater.clone() {
            let ctx = self.context.clone();
            self.update_auto_task = Some(tokio_handle.spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                loop {
                    if updater.should_run_automatic_check(now_epoch_ms()) {
                        let _ = updater.check(false).await;
                        ctx.set_update_snapshot(updater.snapshot());
                    }
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            }));
        }
        {
            let ctx = self.context.clone();
            self.debug_evidence_task = Some(tokio_handle.spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(15));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    ticker.tick().await;
                    let rt = ctx.runtime.clone();
                    let host = ctx.debug_session.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        host.collect_evidence(rt.as_ref());
                    })
                    .await;
                }
            }));
        }
        {
            let tel = self.context.telemetry.clone();
            self.telemetry_task = Some(tokio_handle.spawn(async move {
                let mut last_flush = Instant::now();
                let mut ticker =
                    tokio::time::interval(twilight_core::telemetry::DEFAULT_CHECKPOINT_INTERVAL);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    let queued = tel.checkpoint();
                    if (queued || tel.queued_event_count() > 0)
                        && last_flush.elapsed() >= twilight_core::telemetry::DEFAULT_FLUSH_INTERVAL
                        && tel.flush().await
                    {
                        last_flush = Instant::now();
                    }
                }
            }));
        }
        if let (Some(rt), Some(session)) = (
            self.context.runtime.clone(),
            self.context.debug_session.current(),
        ) && session.state == twilight_core::debug_session::DebugSessionState::Ended
            && let Some(ref pe) = session.pending_export
            && pe.error.is_none()
        {
            let host = self.context.debug_session.clone();
            let ctx = self.context.clone();
            let session_id = session.id.clone();
            let dest = PathBuf::from(&pe.destination);
            let include_crashes = pe.include_crashes;
            tokio_handle.spawn(async move {
                host.set_busy(true, "export");
                let result = match host.attachments_for(&session_id, include_crashes) {
                    Ok(attachments) => {
                        let status_val = host.status_value();
                        twilight_core::debug_session::export_debug_bundle(
                            rt,
                            session,
                            attachments,
                            status_val,
                            dest,
                        )
                        .await
                        .map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e),
                };
                match result {
                    Ok(path) => {
                        host.export_result(None);
                        host.set_busy(false, "");
                        ctx.ui(AppEvent::ShellNotices(
                            crate::app_controller::shell_notices::Event::PushNotice(
                                twilight_ui::overlays::GlobalNoticeRequest {
                                    kind: twilight_ui::overlays::ToastKind::Success,
                                    title: None,
                                    message: format!("已导出调试包：{}", path.display()).into(),
                                    dedupe_key: Some("debug-session-export".into()),
                                    fresh: true,
                                    sticky: None,
                                    duration_ms: None,
                                    action: None,
                                },
                            ),
                        ));
                    }
                    Err(err) => {
                        host.export_result(Some(err.clone()));
                        host.set_notice_error(err.clone());
                        host.set_busy(false, "");
                        ctx.ui(AppEvent::ShellNotices(
                            crate::app_controller::shell_notices::Event::PushNotice(
                                twilight_ui::overlays::GlobalNoticeRequest {
                                    kind: twilight_ui::overlays::ToastKind::Error,
                                    title: None,
                                    message: format!("调试包导出失败：{err}").into(),
                                    dedupe_key: Some("debug-session-export".into()),
                                    fresh: true,
                                    sticky: Some(true),
                                    duration_ms: None,
                                    action: None,
                                },
                            ),
                        ));
                    }
                }
            });
        }
        if let Some(runtime) = self.context.runtime.clone() {
            self.initialize(runtime, cx);
        }
        cx.on_app_quit(|session, cx| {
            session.quitting = true;
            let runtime = (!session.shutdown_complete)
                .then(|| session.context.runtime.clone())
                .flatten();
            let initialization = session.initialization.take();
            let playback_tick = session.playback_tick.take();
            let mut audio_presentation = session.suspend_audio_presentation(cx);
            audio_presentation.extend(session.context.audio_lane.stop());
            if let Some(task) = &initialization {
                task.abort();
            }
            if let Some(task) = session.update_auto_task.take() {
                task.abort();
            }
            if let Some(task) = session.debug_evidence_task.take() {
                task.abort();
            }
            if let Some(task) = session.telemetry_task.take() {
                task.abort();
            }
            if let Some(updater) = &session.updater {
                updater.cancel_download();
            }
            let discord = session.discord.clone();
            let telemetry = session.context.telemetry.clone();
            let debug_session = session.context.debug_session.clone();
            let task = gpui_tokio::Tokio::spawn(cx, async move {
                if let Some(task) = initialization {
                    let _ = task.await;
                }
                if let Some(task) = playback_tick {
                    let _ = task.await;
                }
                for task in audio_presentation {
                    let _ = task.await;
                }
                let _ = telemetry.end_session().await;
                debug_session.flush_on_shutdown();
                discord.disconnect().await;
                if let Some(runtime) = runtime {
                    let _ = runtime.shutdown_async().await;
                }
            });
            async move {
                let _ = task.await;
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if weak.update(cx, |session, cx| session.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn initialize(&mut self, runtime: Arc<TwilightRuntime>, cx: &App) {
        self.download_revision = None;
        self.download_progress = None;
        if self
            .initialization
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            return;
        }
        self.ready = false;
        self.context
            .ready
            .store(false, std::sync::atomic::Ordering::Release);
        let context = self.context.clone();
        self.initialization = Some(gpui_tokio::Tokio::handle(cx).spawn(async move {
            let result = runtime.initialize_async().await;
            if result.is_ok() {
                runtime.restore_configured_remote().await;
            }
            context.send(SessionCommand::Initialized(
                result.map(|_| ()).map_err(|e| e.to_string()),
            ));
        }));
    }

    fn save_checkpoint(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if let Some(main) = self.main {
            self.checkpoint = Some(main.update(cx, |view, window, cx| {
                view.flush_lyrics_settings(cx)?;
                if let Some(editor) = &view.lyric_editor {
                    anyhow::ensure!(editor.update(cx, |editor, cx| { let saved=editor.save(); cx.notify(); saved }), "歌词样式尚未保存，请重试后关闭窗口");
                }
                Ok::<_, anyhow::Error>(SavedWindow::Native(view.presentation_checkpoint(window,cx)))
            })??);
        }
        if let Some(checkpoint) = &self.checkpoint {
            twilight_core::twilight_media::atomic_json::write_json_value_atomic(
                &self.paths.data_dir.join("window-state.json"),
                checkpoint,
                twilight_core::twilight_media::atomic_json::JsonFileOptions {
                    label: "窗口状态",
                    max_bytes: 65536,
                },
                |state: &SavedWindow| state.valid(),
            )?;
        }
        Ok(())
    }

    fn open_main(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if let Some(main) = self.main {
            main.update(cx, |_, window, _| window.activate_window())?;
            #[cfg(windows)]
            if let Some(raw) = self.main_hwnd {
                let hwnd = HWND(raw as _);
                unsafe {
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            self.hidden_since = None;
            return Ok(());
        }
        let mut options = main_window_options(cx);
        if let Some(saved)=&self.checkpoint {saved_main_window::apply(cx,&mut options,saved);}
        let checkpoint = self.checkpoint.clone();
        let context = self.context.clone();
        let companions = self.companions.clone();
        let main = cx.open_window_sync(options, move |window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                context.send(SessionCommand::CloseMain);
                false
            });
            cx.new(|cx| {
                let mut view = TwilightDesktopApp::new(None, window, cx);
                view.adopt_companions(companions,cx);
                if let Some(checkpoint) = checkpoint {
                    checkpoint.restore(&mut view,window,cx);
                } else if cx.global::<SessionContext>().runtime.as_ref().and_then(|rt|rt.app().settings().snapshot().desktop_lyrics).is_some_and(|v|v["enabled"]==true) {
                    view.open_or_focus_desktop_lyrics(cx);
                }
                view
            })
        })?;
        self.main_hwnd = main.update(cx, |_, window, _| {
            crate::capture::extract_window_hwnd(window).map(|h| h.0 as isize)
        })?;
        #[cfg(windows)]
        if let Some(raw) = self.main_hwnd
            && let Err(error) = set_window_aumid(HWND(raw as _), WINDOWS_APP_USER_MODEL_ID)
        {
            tracing::debug!(%error, "set_window_aumid on main hwnd failed");
        }
        #[cfg(windows)]
        {
            self.taskbar_hook.take();
            self.taskbar_hook = self.main_hwnd.and_then(|raw| TaskbarWindowHook::install(HWND(raw as _)).ok());
        }
        self.companions = CompanionWindows::default();
        self.main = Some(main);
        self.hidden_unloaded = false;
        self.hidden_since = None;
        self.was_minimized = false;
        if let Err(error) = self.bind_smtc() {
            self.fail(format!("系统媒体控制不可用：{error}"));
        }
        Ok(())
    }

    fn bind_smtc(&mut self) -> anyhow::Result<()> {
        let enabled = self
            .context
            .runtime
            .as_ref()
            .is_some_and(|r| r.app().settings().shared_snapshot().smtc_enabled);
        #[cfg(windows)]
        let hwnd = self
            .anchor
            .as_ref()
            .and_then(|a| a.hwnd())
            .or_else(|| self.main_hwnd.map(|h| HWND(h as _)));
        #[cfg(not(windows))]
        let hwnd = None;
        self.playback_poll.reset_smtc();
        if enabled {
            self.smtc.rebind_hwnd(hwnd)?;
        } else {
            self.smtc.stop();
            // start() replays the last update. Never replay a track from before disable.
            self.smtc.update(SmtcUpdate { enabled: false, ..Default::default() });
        }
        self.smtc_enabled = enabled;
        Ok(())
    }

    fn fail(&mut self, error: impl Into<String>) {
        let error = error.into();
        if self.last_error.as_ref() != Some(&error) {
            tracing::warn!(%error, "desktop session operation failed");
            self.last_error = Some(error.clone());
            self.context.ui(AppEvent::RuntimeError(error));
        }
    }

    fn enter(&mut self, mode: AfterglowEntryMode, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.quitting || self.phase != AfterglowModePhase::Inactive {
            return Ok(());
        }
        let runtime = self
            .context
            .runtime
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Music Core 尚未就绪"))?;
        anyhow::ensure!(self.ready, "后台服务尚未就绪，请稍后重试");
        anyhow::ensure!(
            runtime.app().playback().native().is_some(),
            "原生音频引擎不可用，无法进入余晖模式"
        );
        #[cfg(target_os = "linux")]
        if twilight_win32::hotkeys::uses_shortcut_portal() {
            self.restore_hotkeys.register_shortcuts(vec![twilight_win32::hotkeys::ShortcutDefinition {
                id: "afterglowRestore".into(),
                label: twilight_win32::locale::active_locale().l("恢复界面", "Restore Window").into(),
                accelerator: AFTERGLOW_RESTORE_ACCELERATORS[0].into(),
                action: PlayerShortcutAction::RestoreAfterglow,
                enabled: true,
            }], true)?;
            self.phase = AfterglowModePhase::Entering;
            self.pending_portal_entry = Some(mode);
            return Ok(());
        }
        let accelerator = register_afterglow_restore_fallback_hotkey(
            &self.restore_hotkeys, &AFTERGLOW_RESTORE_ACCELERATORS,
        ).ok();
        self.finish_entry(mode, accelerator, cx)
    }

    fn finish_entry(&mut self, mode: AfterglowEntryMode, accelerator: Option<String>, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.phase = AfterglowModePhase::Entering;
        let result = (|| -> anyhow::Result<()> {
            self.save_checkpoint(cx)?;
            self.restore_accelerator = accelerator;
            anyhow::ensure!(
                (cfg!(windows) && mode != AfterglowEntryMode::Manual) || self.restore_accelerator.is_some(),
                "afterglow_restore_shortcut_unavailable"
            );
            self.companions.close(cx);
            let show_in_taskbar = mode == AfterglowEntryMode::Minimize;
            #[cfg(windows)]
            { self.anchor = Some(AfterglowAnchorWindow::spawn(show_in_taskbar)?); }
            self.anchor_has_taskbar = cfg!(windows) && show_in_taskbar;
            if let Err(error) = self.bind_smtc() {
                self.fail(format!("系统媒体控制不可用：{error}"));
            }
            #[cfg(windows)]
            self.taskbar_hook.take();
            if let Some(main) = self.main {
                let retiring = main.update(cx, |view, window, cx| {
                    let retiring = view.unload_presentation(cx);
                    window.remove_window();
                    retiring
                })?;
                self.track_retiring_audio_presentation(retiring);
                self.main = None;
            }
            self.main_hwnd = None;
            self.hidden_since = None;
            Ok(())
        })();
        if result.is_ok() {
            self.phase = AfterglowModePhase::Active;
        } else {
            #[cfg(windows)]
            self.anchor.take();
            self.anchor_has_taskbar = false;
            let _ = self.restore_hotkeys.unregister_all();
            self.restore_accelerator = None;
            self.phase = AfterglowModePhase::Inactive;
            let _ = self.bind_smtc();
        }
        result
    }

    fn restore(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.quitting {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if self.pending_portal_entry.take().is_some() {
            self.phase = AfterglowModePhase::Inactive;
            self.restore_hotkeys.unregister_all()?;
        }
        let active = self.phase != AfterglowModePhase::Inactive;
        // A hidden or minimized window still owns its media controls.
        if !active && self.main.is_some() {
            return self.open_main(cx);
        }
        self.phase = AfterglowModePhase::Restoring;
        if let Err(error) = self.open_main(cx) {
            self.phase = if active {
                AfterglowModePhase::Active
            } else {
                AfterglowModePhase::Inactive
            };
            #[cfg(windows)]
            if let Some(anchor) = &self.anchor {
                anchor.minimize();
            }
            return Err(error);
        }
        // Rebind against the recreated live window before disposing the recovery anchor.
        #[cfg(windows)]
        let smtc_rebind = self.main_hwnd.map(|h| HWND(h as _));
        #[cfg(not(windows))]
        let smtc_rebind = None;
        if self.smtc_enabled
            && let Err(error) = self.smtc.rebind_hwnd(smtc_rebind)
        {
            self.fail(format!("恢复系统媒体控制失败：{error}"));
        }
        #[cfg(windows)]
        self.anchor.take();
        self.anchor_has_taskbar = false;
        if let Err(error) = self.restore_hotkeys.unregister_all() {
            self.fail(error.to_string());
        }
        self.restore_accelerator = None;
        self.phase = AfterglowModePhase::Inactive;
        Ok(())
    }

    fn close_main(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(runtime) = &self.context.runtime else {
            self.quit(cx);
            return Ok(());
        };
        let settings = runtime.app().settings().snapshot();
        self.save_checkpoint(cx)?;
        match settings.close_window_behavior {
            CloseWindowBehavior::Quit => self.quit(cx),
            CloseWindowBehavior::Tray => {
                #[cfg(unix)]
                if let Some(main) = self.main {
                    main.update(cx, |_, window, _| window.minimize_window())?;
                }
                #[cfg(windows)]
                if let Some(hwnd) = self.main_hwnd {
                    unsafe {
                        let _ = ShowWindow(HWND(hwnd as _), SW_HIDE);
                    }
                }
                self.hidden_since = Some(Instant::now());
                if matches!(
                    settings.afterglow_auto_entry,
                    AfterglowAutoEntry::Hide | AfterglowAutoEntry::MinimizeOrHide
                ) {
                    self.enter(AfterglowEntryMode::Hide, cx)?;
                }
            }
            CloseWindowBehavior::MiniPlayer => self.enter_mini(cx)?,
        }
        Ok(())
    }

    fn enter_mini(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(main) = self.main else {
            anyhow::bail!("主窗口不可用")
        };
        if !main.update(cx, |view, _, cx| view.show_mini_player(cx))? {
            anyhow::bail!("未能打开迷你播放器")
        }
        #[cfg(unix)]
        main.update(cx, |_, window, _| window.minimize_window())?;
        #[cfg(windows)]
        if let Some(hwnd) = self.main_hwnd {
            unsafe {
                let _ = ShowWindow(HWND(hwnd as _), SW_HIDE);
            }
        }
        self.hidden_since = Some(Instant::now());
        Ok(())
    }
    fn quit(&mut self, cx: &mut Context<Self>) {
        if self.quitting {
            return;
        }
        if let Err(error) = self.save_checkpoint(cx) {
            self.fail(format!("保存窗口失败：{error}"));
            return;
        }
        self.quitting = true;
        let initialization = self.initialization.take();
        let playback_tick = self.playback_tick.take();
        let mut audio_presentation = self.suspend_audio_presentation(cx);
        audio_presentation.extend(self.context.audio_lane.stop());
        // on_app_quit owns final teardown. A failed save must leave these services live.
        let context = self.context.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(task) = initialization {
                let _ = task.await;
            }
            if let Some(task) = playback_tick {
                let _ = task.await;
            }
            for task in audio_presentation {
                let _ = task.await;
            }
            let result = if let Some(runtime) = &context.runtime {
                runtime.shutdown_async().await.map_err(|e| e.to_string())
            } else {
                Ok(())
            };
            context.send(SessionCommand::QuitFinished(result));
        })
        .detach();
    }

    fn track_retiring_audio_presentation(&mut self, retiring: Vec<tokio::task::JoinHandle<()>>) {
        self.retiring_audio_presentation.retain(|task| !task.is_finished());
        self.retiring_audio_presentation.extend(retiring);
    }

    fn suspend_audio_presentation(&mut self, cx: &mut App) -> Vec<tokio::task::JoinHandle<()>> {
        if let Some(main) = self.main
            && let Ok(retiring) = main.update(cx, |view, _, _| view.suspend_audio_presentation())
        {
            self.track_retiring_audio_presentation(retiring);
        }
        std::mem::take(&mut self.retiring_audio_presentation)
    }

    fn retry_runtime(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.quitting {
            return Ok(());
        }
        let runtime = if let Some(runtime) = self.context.runtime.clone() {
            if runtime.app().playback().native().is_none() {
                runtime
                    .app()
                    .attach_native_engine(Arc::new(Engine::new()?))?;
            }
            runtime
        } else {
            let runtime =
                TwilightRuntime::new(desktop_runtime_config(self.paths.clone(), Some(Arc::new(Engine::new()?))))?;
            crate::localization::initialize_host_locale(runtime.app());
            self.context.runtime = Some(runtime.clone());
            self.context.startup_error = None;
            self.context.publish(cx);
            self.save_checkpoint(cx)?;
            if let Some(main) = self.main {
                let retiring = main.update(cx, |view, window, cx| {
                    let retiring = view.unload_presentation(cx);
                    window.remove_window();
                    retiring
                })?;
                self.track_retiring_audio_presentation(retiring);
                self.main = None;
            }
            self.main_hwnd = None;
            self.open_main(cx)?;
            runtime
        };
        crate::app_controller::activate_eq_desktop(runtime.app())?;
        runtime
            .app()
            .playback()
            .set_input_provider(Some(runtime.network_input_provider().clone()))?;
        self.initialize(runtime, cx);
        Ok(())
    }

    fn reconcile_closed_main(&mut self, cx: &mut Context<Self>) {
        if let Some(main) = self.main
            && main.update(cx, |_, _, _| ()).is_err()
        {
            self.main = None;
            self.main_hwnd = None;
            if !self.quitting && !self.hidden_unloaded && self.phase == AfterglowModePhase::Inactive
            {
                if let Err(error) = self.enter(AfterglowEntryMode::Hide, cx) {
                    self.fail(error.to_string());
                }
            }
        }
    }

    fn schedule_playback_tick(&mut self, runtime: &Arc<TwilightRuntime>, cx: &App) {
        if self.initialization.as_ref().is_some_and(|task| !task.is_finished())
            || self.playback_tick.as_ref().is_some_and(|task| !task.is_finished())
            || !self.playback_poll.host_tick_due(Instant::now())
        {
            return;
        }
        let runtime = Arc::clone(runtime);
        let context = self.context.clone();
        self.playback_tick = Some(gpui_tokio::Tokio::handle(cx).spawn_blocking(move || {
            if let Err(error) = runtime.app().playback().tick_shared(now_epoch_ms()) {
                context.send(SessionCommand::Error(error.to_string()));
            }
        }));
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let commands = std::mem::take(
            &mut *self
                .context
                .commands
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for command in commands {
            let result = match command {
                SessionCommand::CloseMain => self.close_main(cx),
                SessionCommand::EnterMiniPlayer=>self.enter_mini(cx),
                SessionCommand::CloseMini => {
                    if let Some(main) = self.main {
                        let _ = main.update(cx, |view, _, cx| view.close_mini_player(cx));
                    }
                    if let Some(handle) = self.companions.mini.take() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    Ok(())
                }
                SessionCommand::EnterAfterglow(mode) => self.enter(mode, cx),
                SessionCommand::Restore => self.restore(cx),
                SessionCommand::ReturnFromMini=>self.restore(cx).map(|()|{
                    if let Some(main)=self.main{let _=main.update(cx,|view,_,cx|view.close_mini_player(cx));}
                    if let Some(companion)=self.companions.mini.take(){let _=companion.update(cx,|_,w,_|w.remove_window());}
                }),
                SessionCommand::Quit => {
                    self.quit(cx);
                    Ok(())
                }
                SessionCommand::Error(error) => {
                    self.fail(error);
                    Ok(())
                }
                SessionCommand::RetryRuntime => self.retry_runtime(cx),
                SessionCommand::DesktopLyricsChanged => self.sync_desktop_lyrics(cx),
                SessionCommand::DetachedLyrics { token, occurrence, result } => {
                    self.accept_detached_lyrics(token, &occurrence, result, cx);
                    Ok(())
                }
                SessionCommand::Initialized(result) => {
                    self.ready = result.is_ok();
                    self.context.ready.store(self.ready,std::sync::atomic::Ordering::Release);
                    if self.ready {
                        self.context.ui(AppEvent::ProviderRegistryReady);
                        if !self.pending_launch_files.is_empty() {
                            let files = std::mem::take(&mut self.pending_launch_files);
                            self.context.ui(AppEvent::OpenAssociatedFiles(files));
                        }
                    }
                    if self.ready
                        && self
                            .context
                            .runtime
                            .as_ref()
                            .is_some_and(|r| r.app().playback().native().is_some())
                    {
                        self.last_error = None;
                        self.context.startup_error = None;
                        self.context.ui(AppEvent::RuntimeRecovered);
                        self.context.publish(cx);
                    }
                    result.map_err(anyhow::Error::msg)
                }
                SessionCommand::SetDiscordRpcEnabled(enabled) => {
                    if let Some(rt) = &self.context.runtime
                        && let Err(err) = rt.app().update_settings(|s| s.discord_rpc_enabled = enabled)
                    {
                        self.fail(err.to_string());
                    }
                    self.discord_enabled = enabled;
                    self.playback_poll.reset_discord();
                    let discord = self.discord.clone();
                    let ctx = self.context.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let _ = discord.set_enabled(enabled).await;
                        ctx.set_discord_status(discord.status());
                    })
                    .detach();
                    Ok(())
                }
                SessionCommand::SetTelemetryEnabled(enabled) => {
                    self.context.telemetry.set_enabled(enabled);
                    self.context.debug_session.set_telemetry_enabled(enabled);
                    Ok(())
                }
                SessionCommand::CheckAppUpdate { manual } => {
                    if let Some(updater) = self.updater.clone() {
                        let ctx = self.context.clone();
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let _ = updater.check(manual).await;
                            ctx.set_update_snapshot(updater.snapshot());
                        })
                        .detach();
                    }
                    Ok(())
                }
                SessionCommand::DownloadAppUpdate => {
                    if let Some(updater) = self.updater.clone() {
                        let ctx = self.context.clone();
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let _ = updater.download().await;
                            ctx.set_update_snapshot(updater.snapshot());
                        })
                        .detach();
                    }
                    Ok(())
                }
                SessionCommand::PauseAppUpdateDownload => {
                    if let Some(updater) = &self.updater {
                        updater.pause_download();
                        self.context.set_update_snapshot(updater.snapshot());
                    }
                    Ok(())
                }
                SessionCommand::CancelAppUpdateDownload => {
                    if let Some(updater) = &self.updater {
                        updater.cancel_download();
                        self.context.set_update_snapshot(updater.snapshot());
                    }
                    Ok(())
                }
                SessionCommand::InstallAppUpdate => (|| -> anyhow::Result<()> {
                    if let Some(updater) = self.updater.clone() {
                        self.save_checkpoint(cx)?;
                        if let Some(rt) = &self.context.runtime {
                            rt.app().prepare_shutdown()?;
                        }
                        let res = updater.launch_installer();
                        self.context.set_update_snapshot(updater.snapshot());
                        res?;
                        self.quit(cx);
                    }
                    Ok(())
                })(),
                SessionCommand::SetAppUpdatePreferences {
                    auto_check,
                    channel,
                    check_interval_hours,
                } => (|| -> anyhow::Result<()> {
                    if let Some(updater) = &self.updater {
                        let res =
                            updater.set_preferences(auto_check, channel, check_interval_hours);
                        self.context.set_update_snapshot(updater.snapshot());
                        res?;
                    }
                    Ok(())
                })(),
                SessionCommand::DismissAppUpdate { skip } => (|| -> anyhow::Result<()> {
                    if let Some(updater) = &self.updater {
                        let res = updater.dismiss_notice(skip);
                        self.context.set_update_snapshot(updater.snapshot());
                        res?;
                    }
                    Ok(())
                })(),
                SessionCommand::NotifyToast {
                    title,
                    body,
                    silent,
                    require_unfocused,
                } => {
                    let allowed = !require_unfocused
                        || (!self.is_main_window_focused(cx) && !self.is_current_dnd_enabled());
                    if allowed {
                        self.emit_toast_notification(&title, &body, silent);
                    }
                    Ok(())
                }
                SessionCommand::SetLoudnessProgress(progress) => {
                    self.loudness_progress = progress;
                    Ok(())
                }
                SessionCommand::QuitFinished(result) => {
                    match result {
                        Ok(()) => {
                            self.shutdown_complete = true;
                            cx.quit();
                            return;
                        }
                        Err(error) => {
                            self.quitting = false;
                            self.context.audio_lane.resume();
                            if let Some(main) = self.main {
                                let _ = main.update(cx, |view, _, _| view.resume_audio_presentation());
                            }
                            let _ = self.restore(cx);
                            self.fail(format!("退出保存失败：{error}"));
                        }
                    }
                    Ok(())
                }
            };
            if let Err(error) = result {
                self.fail(error.to_string());
            }
        }
        if self.quitting {
            self.detached_lyrics.cancel();
            return;
        }
        let instance_msgs: Vec<_> = self
            .single_instance
            .as_ref()
            .map(|srv| srv.events().try_iter().collect())
            .unwrap_or_default();
        for msg in instance_msgs {
            if let Err(error) = self.activate_from_second_instance(&msg.cwd, &msg.argv, cx) {
                self.fail(error.to_string());
            }
        }
        if let Some(runtime) = self.context.runtime.clone() {
            self.poll_platform(&runtime, cx);
            if self.main.is_none() {
                self.poll_companion_commands(cx);
                self.sync_detached_lyrics(&runtime, cx);
                if !self.quitting && self.phase==AfterglowModePhase::Inactive && (self.companions.island.is_some() || runtime.experience_host().overlay_visible()) {
                    let ctx=self.context.clone();
                    let cb=twilight_windows::DynamicIslandCallbacks{on_command:Some(Arc::new(move|cmd|ctx.ui(AppEvent::MiniCommand(cmd)))),..Default::default()};
                    if let Err(error)=crate::plugin_island::reconcile(&mut self.companions.island,&runtime,None,cb,true,cx){tracing::warn!(%error,"detached plugin overlay window");}
                }
                self.companions.sync(&runtime, cx);
            } else {
                self.detached_lyrics.cancel();
            }
            let settings = runtime.app().settings().shared_snapshot();
            #[cfg(windows)]
            if let Some(raw) = self.main_hwnd {
                let hwnd = HWND(raw as _);
                let minimized = unsafe { IsIconic(hwnd).as_bool() };
                let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
                if minimized
                    && !self.was_minimized
                    && matches!(
                        settings.afterglow_auto_entry,
                        AfterglowAutoEntry::Minimize | AfterglowAutoEntry::MinimizeOrHide
                    )
                {
                    if let Err(error) = self.enter(AfterglowEntryMode::Minimize, cx) {
                        self.fail(error.to_string());
                    }
                }
                self.was_minimized = minimized;
                if visible {
                    self.hidden_since = None;
                }
                if !visible
                    && settings.unload_hidden_main_window
                    && self
                        .hidden_since
                        .is_some_and(|t| t.elapsed() >= Duration::from_secs(30))
                {
                    if let Err(error) = self.unload_hidden(cx) {
                        self.fail(error.to_string());
                        self.hidden_since = None;
                    }
                }
            }
        }
        #[cfg(windows)]
        let anchor_events: Vec<_> = self
            .anchor
            .as_ref()
            .map(|anchor| anchor.events().try_iter().collect())
            .unwrap_or_default();
        #[cfg(windows)]
        for event in anchor_events {
            match event {
                AnchorWindowEvent::RestoreRequested => {
                    if let Err(error) = self.restore(cx) {
                        self.fail(error.to_string());
                    }
                }
                AnchorWindowEvent::Taskbar(event) => self.taskbar_event(event, cx),
            }
        }
        self.write_audit(cx);
        if should_suspend_idle_gpu(
            gpu_idle_suspend_enabled(),
            self.quitting,
            cx.has_open_windows(),
            cx.is_gpu_session_suspended(),
            &mut self.empty_windows_since,
            Instant::now(),
            GPU_IDLE_SUSPEND_DELAY,
        ) {
            if cx.suspend_gpu_session() {
                self.empty_windows_since = None;
            } else {
                // Platform still has window handles (or declined); retry after another delay.
                self.empty_windows_since = Some(Instant::now());
            }
        }
        if let Some(runtime) = self.context.runtime.clone() {
            self.schedule_playback_tick(&runtime, cx);
        }
    }

    fn unload_hidden(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if !self.ready || self.quitting {
            return Ok(());
        }
        self.save_checkpoint(cx)?;
        #[cfg(unix)]
        if !self.tray.is_available() {
            self.hidden_since = None;
            return Ok(());
        }
        #[cfg(windows)]
        let anchor = AfterglowAnchorWindow::spawn(false)?;
        #[cfg(windows)]
        self.taskbar_hook.take();
        if let Some(main) = self.main {
            let (companions, retiring) = main.update(cx, |view, window, cx| {
                let companions = view.take_companions();
                let retiring = view.unload_presentation(cx);
                window.remove_window();
                (companions, retiring)
            })?;
            self.companions = companions;
            self.track_retiring_audio_presentation(retiring);
            self.main = None;
        }
        self.main_hwnd = None;
        self.hidden_unloaded = true;
        self.hidden_since = None;
        #[cfg(windows)]
        { self.anchor = Some(anchor); }
        self.anchor_has_taskbar = false;
        if let Err(error) = self.bind_smtc() {
            self.fail(error.to_string());
        }
        Ok(())
    }

    fn poll_companion_commands(&mut self, cx: &App) {
        use twilight_windows::common::MiniPlayerCommand as M;
        use twilight_windows::desktop_lyrics::DesktopLyricsTransportAction as L;
        let events = std::mem::take(
            &mut *self
                .context
                .events
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        let mut pending = Vec::new();
        for event in events {
            let transport = match event {
                AppEvent::MiniCommand(command) => match command {
                    M::TogglePlay => Some(Transport::Toggle),
                    M::Play => Some(Transport::Play),
                    M::Pause => Some(Transport::Pause),
                    M::ToggleFavorite => Some(Transport::Favorite),
                    M::Previous => Some(Transport::Previous),
                    M::Next => Some(Transport::Next),
                    M::Seek { value } => {
                        value.is_finite().then_some(Transport::Seek(value.max(0.)))
                    }
                    M::SetVolume { value } => Some(Transport::Volume(value)),
                    M::CyclePlayMode => Some(Transport::CycleMode),
                    M::SetPlayMode { value } => Some(Transport::Mode(match value {
                        twilight_windows::common::MiniPlayerPlayMode::Sequential => {
                            PlaybackOrderMode::Sequential
                        }
                        twilight_windows::common::MiniPlayerPlayMode::ListLoop => {
                            PlaybackOrderMode::ListLoop
                        }
                        twilight_windows::common::MiniPlayerPlayMode::Repeat => {
                            PlaybackOrderMode::Repeat
                        }
                        twilight_windows::common::MiniPlayerPlayMode::Shuffle => {
                            PlaybackOrderMode::Shuffle
                        }
                        twilight_windows::common::MiniPlayerPlayMode::Heart => {
                            PlaybackOrderMode::Heart
                        }
                    })),
                },
                AppEvent::LyricsTransport(command) => Some(match command {
                    L::PlayPause => Transport::Toggle,
                    L::Previous => Transport::Previous,
                    L::Next => Transport::Next,
                }),
                other => {
                    pending.push(other);
                    None
                }
            };
            if let Some(transport) = transport {
                self.transport(cx, transport);
            }
        }
        self.context
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(pending);
    }

    fn show_ui(&mut self, event: Option<AppEvent>, cx: &mut Context<Self>) {
        if let Err(error) = self.restore(cx) {
            self.fail(error.to_string());
            return;
        }
        if let Some(event) = event {
            self.context.ui(event);
        }
    }

    fn sync_desktop_lyrics(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(rt) = &self.context.runtime else { return Ok(()); };
        let settings = crate::desktop_lyrics_preferences::presentation(&rt.app().settings().snapshot())?;
        if let Some(main) = self.main {
            main.update(cx, |view, _, cx| view.sync_desktop_lyrics_preferences(cx))?;
        } else if let Some(handle) = self.companions.lyrics {
            if settings.enabled {
                handle.update(cx, |v, _, cx| { v.accept_settings(settings); cx.notify(); })?;
            } else {
                self.companions.lyrics.take();
                handle.update(cx, |_, w, _| w.remove_window())?;
            }
        } else if settings.enabled {
            let handle = crate::desktop_lyrics_preferences::open_window(Some(rt.clone()), self.context.events.clone(),
                Default::default(), crate::desktop_lyrics_preferences::clock(&rt.app().playback().snapshot().clock,now_epoch_ms().max(0) as u64),cx)?;
            self.companions.lyrics=Some(handle);
        }
        Ok(())
    }

    fn toggle_desktop_lyrics(&mut self, runtime:&TwilightRuntime,cx:&mut Context<Self>) {
        let result=(||->anyhow::Result<()> {
            let current=crate::desktop_lyrics_preferences::parsed(&runtime.app().settings().snapshot())?;
            crate::desktop_lyrics_preferences::patch(runtime.app(),serde_json::json!({"enabled":!current.enabled}))?;
            self.sync_desktop_lyrics(cx)
        })();
        if let Err(e)=result {self.fail(e.to_string());}
    }

    fn toggle_desktop_lyrics_lock(&mut self, runtime: &TwilightRuntime, cx: &mut Context<Self>) {
        let result = (|| -> anyhow::Result<()> {
            let current = crate::desktop_lyrics_preferences::parsed(&runtime.app().settings().snapshot())?;
            crate::desktop_lyrics_preferences::patch(runtime.app(), serde_json::json!({"locked":!current.locked}))?;
            self.sync_desktop_lyrics(cx)
        })();
        if let Err(e) = result { self.fail(e.to_string()); }
    }

    #[cfg(target_os = "linux")]
    fn poll_shortcut_portal(&mut self, cx: &mut Context<Self>) {
        if let Some(statuses) = self.hotkeys.poll_portal() {
            self.context.set_hotkey_statuses(statuses);
        }
        if let Some(statuses) = self.media_hotkeys.poll_portal() {
            for status in statuses.into_iter().filter(|s| s.error.is_some()) {
                tracing::warn!(label = %status.label, error = ?status.error, "afterglow media key unavailable");
            }
        }
        let Some(statuses) = self.restore_hotkeys.poll_portal() else { return };
        if self.quitting { return; }
        let key = statuses.into_iter().find(|s| s.registered && s.action == PlayerShortcutAction::RestoreAfterglow);
        if let Some(key) = key {
            if let Some(mode) = self.pending_portal_entry.take() {
                if let Err(error) = self.finish_entry(mode, Some(key.accelerator), cx) {
                    self.fail(error.to_string());
                }
            } else if self.phase == AfterglowModePhase::Active {
                self.restore_accelerator = Some(key.accelerator);
            }
        } else if self.phase != AfterglowModePhase::Inactive {
            self.show_ui(None, cx);
            self.fail(twilight_win32::locale::active_locale().l(
                "桌面未授予恢复快捷键，已保留主窗口", "Restore shortcut unavailable. The main window stays open.",
            ));
        }
    }

    fn poll_platform(&mut self, runtime: &Arc<TwilightRuntime>, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.poll_shortcut_portal(cx);
        #[cfg(windows)]
        let events: Vec<_> = self
            .taskbar_hook
            .as_ref()
            .map(|hook| hook.events().try_iter().collect())
            .unwrap_or_default();
        #[cfg(windows)]
        for event in events {
            self.taskbar_event(event, cx);
        }
        let settings = runtime.app().settings().shared_snapshot();
        if settings.smtc_enabled != self.smtc_enabled
            && let Err(error) = self.bind_smtc()
        {
            self.fail(error.to_string());
        }
        let media_fallback = self.phase == AfterglowModePhase::Active && !self.smtc.status().active;
        if self.media_fallback != media_fallback {
            self.media_fallback = media_fallback;
            let definitions = [
                ("MediaPlayPause", PlayerShortcutAction::PlayPause),
                ("MediaNextTrack", PlayerShortcutAction::Next),
                ("MediaPreviousTrack", PlayerShortcutAction::Previous),
                ("MediaStop", PlayerShortcutAction::Custom(0xb2)),
            ]
            .into_iter()
            .map(
                |(key, action)| twilight_win32::hotkeys::ShortcutDefinition {
                    id: format!("afterglow-{key}"),
                    accelerator: key.into(),
                    label: key.into(),
                    action,
                    enabled: true,
                },
            )
            .collect();
            match self
                .media_hotkeys
                .register_shortcuts(definitions, media_fallback)
            {
                Ok(statuses) => {
                    for status in statuses {
                        if let Some(error) = status.error {
                            tracing::warn!(
                                label = %status.label,
                                error = %error,
                                "afterglow fallback media key unavailable"
                            );
                        }
                    }
                }
                Err(error) => self.fail(error.to_string()),
            }
        }
        let hotkeys_unchanged = self.hotkey_settings.as_ref().is_some_and(
            |(enabled, bindings, overrides)| {
                *enabled == settings.global_shortcuts
                    && bindings == &settings.global_shortcut_bindings
                    && overrides == &settings.shortcut_enabled
            },
        );
        if !hotkeys_unchanged {
            let bindings: GlobalShortcutBindings = serde_json::from_value(
                serde_json::to_value(&settings.global_shortcut_bindings).unwrap(),
            )
            .unwrap();
            let disabled: Vec<_> = settings
                .shortcut_enabled
                .iter()
                .filter(|(_, on)| !**on)
                .map(|(id, _)| id.as_str())
                .collect();
            match self.hotkeys.register_shortcuts(
                build_player_shortcut_definitions(&bindings, &disabled),
                settings.global_shortcuts,
            ) {
                Ok(statuses) => {
                    self.context.set_hotkey_statuses(statuses);
                }
                Err(error) => {
                    self.fail(error.to_string());
                }
            }
            self.hotkey_settings = Some((
                settings.global_shortcuts,
                settings.global_shortcut_bindings.clone(),
                settings.shortcut_enabled.clone(),
            ));
        }
        let events: Vec<_> = self.tray.events().try_iter().collect();
        for event in events {
            match event {
                #[cfg(windows)]
                TrayEvent::PlaybackPanel => self.open_tray_panel(cx),
                TrayEvent::Quit => self.quit(cx),
                TrayEvent::ToggleAfterglow => {
                    let entering = self.phase == AfterglowModePhase::Inactive;
                    let result = if entering {
                        self.enter(AfterglowEntryMode::Manual, cx)
                    } else {
                        self.restore(cx)
                    };
                    if let Err(error) = result {
                        if entering {
                            let body = match error.to_string().as_str() {
                                "afterglow_restore_shortcut_unavailable" => {
                                    "恢复快捷键都被占用了".to_string()
                                }
                                other => other.to_string(),
                            };
                            self.emit_toast_notification("暂时无法进入余晖模式", &body, true);
                        }
                        self.fail(error.to_string());
                    }
                }
                TrayEvent::RestoreMainWindow => self.show_ui(None, cx),
                TrayEvent::OpenSettings => self.show_ui(
                    Some(AppEvent::Shell(
                        twilight_shell::view_model::ShellAction::OpenTool(TitleBarTool::Settings),
                    )),
                    cx,
                ),
                TrayEvent::OpenMiniPlayer => self.show_ui(Some(AppEvent::ShowMiniPlayer(true)), cx),
                TrayEvent::ToggleDesktopLyrics => self.toggle_desktop_lyrics(runtime,cx),
                TrayEvent::ToggleFavorite => self.transport(cx, Transport::Favorite),
                TrayEvent::ToggleDesktopLyricsLock => self.toggle_desktop_lyrics_lock(runtime, cx),
                TrayEvent::TogglePlay => self.transport(cx, Transport::Toggle),
                TrayEvent::Previous => self.transport(cx, Transport::Previous),
                TrayEvent::Next => self.transport(cx, Transport::Next),
                TrayEvent::SetPlayMode(mode) => self.transport(
                    cx,
                    Transport::Mode(match mode {
                        TrayPlayMode::Sequential => PlaybackOrderMode::Sequential,
                        TrayPlayMode::ListLoop => PlaybackOrderMode::ListLoop,
                        TrayPlayMode::Repeat => PlaybackOrderMode::Repeat,
                        TrayPlayMode::Shuffle => PlaybackOrderMode::Shuffle,
                        TrayPlayMode::Heart => PlaybackOrderMode::Heart,
                    }),
                ),
            }
        }
        let events: Vec<_> = self.smtc.events().try_iter().collect();
        for event in events {
            let command = match event {
                    #[cfg(unix)]
                    SmtcEvent::Raise => { self.show_ui(None, cx); continue; }
                    #[cfg(unix)]
                    SmtcEvent::Quit => { self.quit(cx); break; }
                    #[cfg(unix)]
                    SmtcEvent::Toggle => Transport::Toggle,
                    #[cfg(unix)]
                    SmtcEvent::SeekBy {delta_seconds} => Transport::SeekBy(delta_seconds),
                    #[cfg(unix)]
                    SmtcEvent::Volume {volume} => Transport::Volume(volume),
                    SmtcEvent::Button { button } => match button {
                        SmtcButton::Play => Transport::Play,
                        SmtcButton::Pause => Transport::Pause,
                        SmtcButton::Stop => Transport::Stop,
                        SmtcButton::Next => Transport::Next,
                        SmtcButton::Previous => Transport::Previous,
                        SmtcButton::FastForward => Transport::SeekBy(10.),
                        SmtcButton::Rewind => Transport::SeekBy(-10.),
                    },
                    SmtcEvent::Position { position_seconds } => Transport::Seek(position_seconds),
                    SmtcEvent::Shuffle { shuffle } => Transport::Mode(if shuffle {
                        PlaybackOrderMode::Shuffle
                    } else {
                        PlaybackOrderMode::Sequential
                    }),
                    SmtcEvent::Repeat { auto_repeat_mode } => {
                        Transport::Mode(match auto_repeat_mode {
                            SmtcRepeatMode::Track => PlaybackOrderMode::Repeat,
                            SmtcRepeatMode::List => PlaybackOrderMode::ListLoop,
                            _ => PlaybackOrderMode::Sequential,
                        })
                    }
                };
            self.transport(cx, command);
        }
        let hotkeys: Vec<_> = self
            .hotkeys
            .events()
            .try_iter()
            .chain(self.restore_hotkeys.events().try_iter())
            .chain(self.media_hotkeys.events().try_iter())
            .collect();
        for event in hotkeys {
            match event.action {
                PlayerShortcutAction::RestoreAfterglow => self.show_ui(None, cx),
                PlayerShortcutAction::ToggleDesktopLyrics => self.toggle_desktop_lyrics(runtime,cx),
                PlayerShortcutAction::ToggleDesktopLyricsLock => self.toggle_desktop_lyrics_lock(runtime, cx),
                PlayerShortcutAction::VolumeUp => {
                    self.transport(cx, Transport::VolumeBy(0.05))
                }
                PlayerShortcutAction::VolumeDown => {
                    self.transport(cx, Transport::VolumeBy(-0.05))
                }
                PlayerShortcutAction::Previous => self.transport(cx, Transport::Previous),
                PlayerShortcutAction::Next => self.transport(cx, Transport::Next),
                PlayerShortcutAction::PlayPause => self.transport(cx, Transport::Toggle),
                PlayerShortcutAction::Pause => self.transport(cx, Transport::Pause),
                PlayerShortcutAction::Custom(0xb2) => self.transport(cx, Transport::Stop),
                PlayerShortcutAction::Custom(_) => {}
            }
        }
        let update_snap = self.updater.as_ref().map(|u| {
            let snap = u.snapshot();
            self.context.set_update_snapshot(snap.clone());
            snap
        });
        let scan_snap = runtime.app().scan_service().snapshot();
        let downloads = runtime.downloads();
        let revision = downloads.revision();
        let download_tasks = if self.download_revision == Some(revision) {
            Vec::new()
        } else {
            let tasks = downloads.list();
            self.download_progress = download_taskbar_progress(&tasks);
            self.download_revision = Some(revision);
            tasks
        };
        let (tb_state, tb_completed, tb_total) = taskbar_progress(
            update_snap.as_ref(),
            self.download_progress,
            &scan_snap,
            self.loudness_progress,
        );
        #[cfg(windows)]
        let taskbar_hwnd = self.taskbar_hwnd();
        #[cfg(windows)]
        if let (Some(bar), Some(hwnd)) = (&mut self.taskbar, taskbar_hwnd) {
            let _ = bar.set_progress(hwnd, tb_state, tb_completed, tb_total);
        }
        self.poll_background_toasts(
            cx,
            runtime,
            update_snap.as_ref(),
            &download_tasks,
            &scan_snap,
        );

        let Some(state) = runtime.app().playback().try_shared_snapshot() else {
            self.context.set_discord_status(self.discord.status());
            return;
        };
        let current = state.window.as_ref().and_then(|w| w.current.as_ref());
        let favorite = runtime.observe_favorite(current);
        let playing = state.clock.state == PlaybackTransportState::Playing;
        self.context.telemetry.observe_playback(playing);
        self.playback_poll.observe(&state);
        self.sync_discord_presence(settings.discord_rpc_enabled, &state, cx);
        #[cfg(target_os="linux")]
        self.smtc.sync_volume(state.volume);
        self.playback_poll.publish_smtc(
            &state,
            settings.smtc_enabled && self.smtc_enabled,
            runtime.artwork().revision(),
            Instant::now(),
            |track, snapshot| crate::library_projection::CoverResolver::new(runtime)
                .playback_cover(track, snapshot, twilight_core::ArtworkSize::Grid),
            |update| self.smtc.update(update),
        );
        #[cfg(windows)]
        if let (Some(bar), Some(hwnd)) = (&mut self.taskbar, taskbar_hwnd) {
            let buttons = self.playback_poll.thumbbar(
                settings.taskbar_thumbar_buttons_enabled,
                playing,
                &favorite,
                is_system_integrated_ui_dark(),
            );
            let _ = bar.refresh(hwnd, buttons, false);
        }
        self.playback_poll.publish_tray(
            &state,
            &settings,
            &favorite,
            self.phase != AfterglowModePhase::Inactive,
            self.restore_accelerator.as_deref().unwrap_or(AFTERGLOW_RESTORE_ACCELERATORS[0]),
            |menu| self.tray.update(menu),
        );
        #[cfg(windows)]
        if let Some(window)=self.tray_panel {
            let poll=&self.playback_poll;
            if window.update(cx,|panel,_,cx|{
                panel.sync(&poll.tray,state.volume, runtime.artwork().revision(),||{
                    crate::library_projection::CoverResolver::new(runtime)
                        .playback_cover(poll.track(),poll.snapshot.as_ref(),twilight_core::ArtworkSize::Grid)
                },cx)
            }).is_err(){self.tray_panel=None;}
        }
    }

    fn taskbar_event(&mut self, event: TaskbarEvent, cx: &mut Context<Self>) {
        match event {
            TaskbarEvent::BrowserHistory { forward, at } => {
                if let Some(main) = self.main {
                    let _ = main.update(cx, |view, window, cx| view.handle_browser_history(forward, at, window, cx));
                }
            }
            TaskbarEvent::Created => {
                #[cfg(windows)]
                if let Some(bar) = &mut self.taskbar {
                    bar.on_taskbar_button_created();
                }
            }
            TaskbarEvent::Command(command) => {
                self.transport(cx, match command {
                    ThumbbarCommand::TogglePlay => Transport::Toggle,
                    ThumbbarCommand::Previous => Transport::Previous,
                    ThumbbarCommand::Next => Transport::Next,
                    ThumbbarCommand::ToggleFavorite => Transport::Favorite,
                });
            }
        }
    }

    fn transport(&self, cx: &App, command: Transport) {
        if self.quitting {
            return;
        }
        if let Some(runtime) = self.context.runtime.clone() {
            self.context.audio_lane.submit_system(
                runtime,
                self.context.events.clone(),
                self.context.audio_command_errors(),
                cx,
                command,
            );
        }
    }

    fn write_audit(&self, cx: &App) {
        let Some(path) = &self.audit_path else {
            return;
        };
        let playback = self
            .context
            .runtime
            .as_ref()
            .and_then(|r| r.app().playback().try_shared_snapshot());
        if self.context.runtime.is_some() && playback.is_none() {
            return;
        }
        let mini_show_remaining = self
            .context
            .runtime
            .as_ref()
            .and_then(|r| {
                crate::app_controller::mini_preferences::parsed(&r.app().settings().snapshot())
                    .ok()
                    .map(|s| s.show_remaining)
            })
            .unwrap_or(false);
        let mini_is_live = playback.as_ref().is_some_and(|p| {
            p.window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .is_some_and(|e| {
                    let snap = self.playback_poll.audit_snapshot(e);
                    crate::app_controller::compact_bar_controller::live_stream(
                        &e.track_id,
                        e.track.is_some(),
                        snap.as_deref(),
                        p.clock.duration,
                    )
                })
        });
        let cached_stream_title = playback
            .as_ref()
            .and_then(|p| p.stream_title.as_deref())
            .unwrap_or("");
        #[cfg(windows)]
        let anchor_id = self.anchor.as_ref().and_then(|a| a.hwnd()).map(|h| h.0 as isize);
        #[cfg(unix)]
        let anchor_id = None::<isize>;
        let data = serde_json::json!({"pid":std::process::id(), "phase":self.phase, "mainHwnd":self.main_hwnd,
            "hiddenUnloaded":self.hidden_unloaded, "anchorHwnd":anchor_id, "restoreAccelerator":self.restore_accelerator,
            "favorite":self.context.runtime.as_ref().map(|r|r.observe_favorite(playback.as_ref().and_then(|s|s.window.as_ref()?.current.as_ref())).liked), "smtc":self.smtc.status(), "ready":self.ready, "quitting":self.quitting, "error":self.last_error, "runtimeIdentity":self.context.runtime.as_ref().map(|r| Arc::as_ptr(r) as usize),
            "native":self.context.runtime.as_ref().and_then(|r| r.app().playback().observed_native_playback_info(None)).map(|p| serde_json::json!({"state":p.state,"position":p.position,"volume":p.volume,"actualBackend":p.actual_backend,"rate":p.actual_sample_rate,"sourceChannels":p.source_channels,"replayGainDb":p.replay_gain_db,"loudnorm":p.loudnorm_active,"queueIndex":p.queue_index,"queueRevision":p.queue_revision,"source":p.source,"streamTitle":cached_stream_title,"boundaries":p.natural_boundaries})),
            "track":playback.as_ref().and_then(|p| p.window.as_ref()?.current.as_ref()?.track.as_ref()).map(|t| serde_json::json!({"title":t.title,"artist":t.artist,"album":t.album,"cover":t.cover_ref,"sampleRate":t.sample_rate,"bitDepth":t.bits_per_sample})),
            "volume":playback.as_ref().map(|p|p.volume), "playMode":playback.as_ref().map(|p|p.play_mode),
            "miniPlayerState":{"showRemaining":mini_show_remaining,"isLive":mini_is_live},
            "miniElements":cx.try_global::<twilight_ui::audit::NativeUiAudit>().map(|a|a.elements.iter().filter(|(id,_)|id.starts_with("mp-")).collect::<std::collections::BTreeMap<_,_>>()),
            "queueIndex":playback.as_ref().and_then(|p| p.window.as_ref().map(|w| w.queue.index)),
            "queueId":playback.as_ref().and_then(|p| p.window.as_ref().map(|w| &w.queue.id)),
            "position":playback.as_ref().map(|p| p.clock.position), "transport":playback.as_ref().map(|p| format!("{:?}", p.clock.state)),
            "scan":self.context.runtime.as_ref().map(|r| r.app().scan_service().snapshot())});
        if let Err(error) = crate::app_controller::write_audit_file_atomic(
            path,
            "session.tmp",
            &data.to_string(),
        ) {
            tracing::warn!(%error, "cannot write desktop session audit state");
        }
    }

    #[cfg(windows)]
    fn taskbar_hwnd(&self) -> Option<HWND> {
        resolve_taskbar_hwnd(
            self.main_hwnd,
            self.anchor.as_ref().and_then(|anchor| anchor.hwnd()),
            self.anchor_has_taskbar,
        )
    }

    fn activate_from_second_instance(
        &mut self,
        cwd: &str,
        argv: &[String],
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if self.quitting {
            return Ok(());
        }
        if self.phase != AfterglowModePhase::Inactive || self.main.is_none() {
            self.restore(cx)?;
        } else {
            self.open_main(cx)?;
        }
        if let Some(main) = self.main {
            let _ = main.update(cx, |view, _, cx| view.close_mini_player(cx));
        }
        if let Some(companion) = self.companions.mini.take() {
            let _ = companion.update(cx, |_, w, _| w.remove_window());
        }
        let files = extract_associated_file_paths(argv, Path::new(cwd), |p| p.is_file());
        if !files.is_empty() {
            if self.ready && self.main.is_some() {
                self.context.ui(AppEvent::OpenAssociatedFiles(files));
            } else {
                self.pending_launch_files.extend(files);
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    fn is_main_window_focused(&self, cx: &mut Context<Self>) -> bool {
        self.main.is_some_and(|main| main.is_active(cx).unwrap_or_default())
    }

    #[cfg(windows)]
    fn is_main_window_focused(&self, _: &mut Context<Self>) -> bool {
        if self.main.is_none() {
            return false;
        }
        let Some(raw) = self.main_hwnd else {
            return false;
        };
        let hwnd = HWND(raw as _);
        unsafe {
            IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && GetForegroundWindow() == hwnd
        }
    }

    fn is_current_dnd_enabled(&self) -> bool {
        let Some(rt) = &self.context.runtime else {
            return false;
        };
        Self::is_dnd_enabled(rt)
    }

    fn is_dnd_enabled(runtime: &TwilightRuntime) -> bool {
        twilight_core::twilight_db::personal::get_app_kv_domain(
            runtime.app().db(),
            "twilight-echo:notice-do-not-disturb",
        )
        .ok()
        .flatten()
        .is_some_and(|(_, val)| val == "true")
    }

    fn emit_toast_notification(&self, title: &str, body: &str, silent: bool) {
        let req = ToastNotificationRequest::new(title, body, silent);
        if let Err(error) = show_toast_with_tray_fallback(&req, Some(&self.tray)) {
            tracing::debug!(%error, title, "OS toast notification skipped");
        }
    }

    fn sync_discord_presence(
        &mut self,
        enabled: bool,
        state: &twilight_core::PlaybackCoordinatorState,
        cx: &Context<Self>,
    ) {
        if enabled != self.discord_enabled {
            self.discord_enabled = enabled;
            self.playback_poll.reset_discord();
            let discord = self.discord.clone();
            let ctx = self.context.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                let _ = discord.set_enabled(enabled).await;
                ctx.set_discord_status(discord.status());
            })
            .detach();
        }
        self.context.set_discord_status(self.discord.status());
        if !enabled {
            return;
        }
        let activity = match self.playback_poll.presence(state, now_epoch_ms()) {
            Presence::Set(activity) => Some(activity),
            Presence::Clear => None,
            Presence::Unchanged => return,
        };
        let discord = self.discord.clone();
        let ctx = self.context.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(activity) = activity {
                let _ = discord.update_activity(activity).await;
            } else {
                let _ = discord.clear_activity().await;
            }
            ctx.set_discord_status(discord.status());
        })
        .detach();
    }

    fn poll_background_toasts(
        &mut self,
        cx: &mut Context<Self>,
        runtime: &TwilightRuntime,
        update_snap: Option<&AppUpdateSnapshot>,
        downloads: &[CoreDownloadTask],
        scan: &twilight_core::ScanJobSnapshot,
    ) {
        let mut pending_toasts: Vec<(&'static str, String)> = Vec::new();

        if let Some(snap) = update_snap
            && let Some(ref notice) = snap.notice
            && self.last_update_notice_id.as_deref() != Some(notice.id.as_str())
        {
            self.last_update_notice_id = Some(notice.id.clone());
            match notice.kind.as_str() {
                "ready" => pending_toasts.push((
                    "更新已就绪",
                    format!("{} v{} 已下载并校验完成，可立即安装。", twilight_ui::PRODUCT_NAME, notice.version),
                )),
                "available" => pending_toasts.push((
                    "发现新版本",
                    format!("{} v{} 已发布，可在设置中查看或下载。", twilight_ui::PRODUCT_NAME, notice.version),
                )),
                _ => {}
            }
        }

        for task in downloads {
            if matches!(
                task.status,
                ProviderDownloadStatus::Completed | ProviderDownloadStatus::Failed
            ) {
                let key = format!("{}:{:?}", task.id, task.status);
                if self.seen_download_terminals.insert(key) {
                    match task.status {
                        ProviderDownloadStatus::Completed => {
                            let body = if task.track.artist.trim().is_empty() {
                                task.track.title.clone()
                            } else {
                                format!("{} - {}", task.track.title, task.track.artist)
                            };
                            pending_toasts.push(("下载完成", body));
                        }
                        ProviderDownloadStatus::Failed => {
                            let body = task
                                .error
                                .clone()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| format!("{} 下载失败", task.track.title));
                            pending_toasts.push(("下载失败", body));
                        }
                        _ => {}
                    }
                }
            }
        }

        let scan_key = (scan.job_id, scan.state);
        if self.last_scan_state != Some(scan_key) {
            let prev_was_active = self
                .last_scan_state
                .is_some_and(|(prev_id, prev_st)| prev_id == scan.job_id && prev_st.is_active());
            self.last_scan_state = Some(scan_key);
            if scan.job_id > 0 && prev_was_active {
                match scan.state {
                    ScanJobState::Completed => pending_toasts.push((
                        "曲库扫描完成",
                        format!("已处理 {} 个文件", scan.progress.total_files),
                    )),
                    ScanJobState::Failed => {
                        let body = scan
                            .error
                            .clone()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "曲库扫描过程中发生错误".into());
                        pending_toasts.push(("曲库扫描失败", body));
                    }
                    _ => {}
                }
            }
        }

        if pending_toasts.is_empty() {
            return;
        }
        if self.is_main_window_focused(cx) || Self::is_dnd_enabled(runtime) {
            return;
        }
        for (title, body) in pending_toasts {
            self.emit_toast_notification(title, &body, false);
        }
    }
}

/// Resolves the taskbar-owning HWND for `ITaskbarList3` progress & thumbar updates.
/// `WS_EX_TOOLWINDOW` anchors (`anchor_has_taskbar == false`) never resolve to a taskbar HWND.
#[cfg(windows)]
pub fn resolve_taskbar_hwnd(
    main_hwnd: Option<isize>,
    anchor_hwnd: Option<HWND>,
    anchor_has_taskbar: bool,
) -> Option<HWND> {
    main_hwnd
        .map(|h| HWND(h as _))
        .or_else(|| anchor_has_taskbar.then_some(anchor_hwnd).flatten())
}

/// Computes a Discord Rich Presence activity payload when a track is actively playing,
/// using Unix timestamps (`start_time_ms` / `end_time_ms`).
pub fn compute_discord_activity(
    title: &str,
    artist: &str,
    album: Option<&str>,
    playing: bool,
    position_sec: f64,
    duration_sec: f64,
    now_ms: i64,
) -> Option<DiscordActivityData> {
    if !playing {
        return None;
    }
    let (start_ms, _, end_ms) = discord_times(position_sec, duration_sec, now_ms);
    Some(discord_activity(title, artist, album, start_ms, end_ms))
}

fn discord_times(position_sec: f64, duration_sec: f64, now_ms: i64) -> (i64, i64, Option<i64>) {
    let pos_ms = (position_sec.max(0.0) * 1000.0).round() as i64;
    let dur_ms = (duration_sec.max(0.0) * 1000.0).round() as i64;
    let start_ms = (now_ms - pos_ms).max(1_000);
    let end_ms = (dur_ms > pos_ms).then_some(now_ms + (dur_ms - pos_ms));
    (start_ms, dur_ms, end_ms)
}

fn discord_activity(
    title: &str,
    artist: &str,
    album: Option<&str>,
    start_ms: i64,
    end_ms: Option<i64>,
) -> DiscordActivityData {
    DiscordActivityData {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string),
        playing: true,
        start_time_ms: Some(start_ms),
        end_time_ms: end_ms,
    }
}

/// Aggregates Windows taskbar progress across AppUpdate > Provider downloads > Library scan / Loudness.
type TaskbarProgress = (TaskbarProgressState, u64, u64);

pub fn compute_taskbar_progress(
    update_snap: Option<&AppUpdateSnapshot>,
    downloads: &[CoreDownloadTask],
    scan: &twilight_core::ScanJobSnapshot,
    loudness_progress: Option<(usize, usize)>,
) -> TaskbarProgress {
    taskbar_progress(update_snap, download_taskbar_progress(downloads), scan, loudness_progress)
}

fn download_taskbar_progress(downloads: &[CoreDownloadTask]) -> Option<TaskbarProgress> {
    let (mut total, mut completed, mut any_downloading) = (0_u64, 0_u64, false);
    for task in downloads.iter().filter(|task| !task.status.is_terminal()) {
        total = total.saturating_add(1000);
        completed = completed.saturating_add((task.progress.clamp(0.0, 1.0) * 1000.0).round() as u64);
        any_downloading |= task.status == ProviderDownloadStatus::Downloading;
    }
    if any_downloading {
        Some((TaskbarProgressState::Normal, completed.min(total), total))
    } else if total > 0 {
        Some((TaskbarProgressState::Indeterminate, 0, 0))
    } else {
        None
    }
}

fn taskbar_progress(
    update_snap: Option<&AppUpdateSnapshot>,
    downloads: Option<TaskbarProgress>,
    scan: &twilight_core::ScanJobSnapshot,
    loudness_progress: Option<(usize, usize)>,
) -> TaskbarProgress {
    if let Some(snap) = update_snap {
        let p = &snap.progress;
        match p.phase {
            AppUpdateProgressPhase::Resolving => {
                return (TaskbarProgressState::Indeterminate, 0, 0);
            }
            AppUpdateProgressPhase::Downloading
            | AppUpdateProgressPhase::Retrying
            | AppUpdateProgressPhase::Verifying
            | AppUpdateProgressPhase::Installing => {
                if p.total_bytes > 0 {
                    return (
                        TaskbarProgressState::Normal,
                        p.received_bytes.min(p.total_bytes),
                        p.total_bytes,
                    );
                }
                return (TaskbarProgressState::Indeterminate, 0, 0);
            }
            AppUpdateProgressPhase::Paused | AppUpdateProgressPhase::Cancelling => {
                if p.total_bytes > 0 {
                    return (
                        TaskbarProgressState::Paused,
                        p.received_bytes.min(p.total_bytes),
                        p.total_bytes,
                    );
                }
                return (TaskbarProgressState::Indeterminate, 0, 0);
            }
            AppUpdateProgressPhase::Idle
            | AppUpdateProgressPhase::Cancelled
            | AppUpdateProgressPhase::Ready
            | AppUpdateProgressPhase::Error => {}
        }
    }

    if let Some(progress) = downloads {
        return progress;
    }

    if scan.state.is_active() {
        let total = scan.progress.total_files as u64;
        let completed = scan.progress.checked_files as u64;
        if scan.state == ScanJobState::Paused {
            return (
                TaskbarProgressState::Paused,
                completed.min(total.max(1)),
                total.max(1),
            );
        }
        if total > 0 {
            return (TaskbarProgressState::Normal, completed.min(total), total);
        }
        return (TaskbarProgressState::Indeterminate, 0, 0);
    }

    if let Some((completed, total)) = loudness_progress {
        if total > 0 {
            return (
                TaskbarProgressState::Normal,
                (completed as u64).min(total as u64),
                total as u64,
            );
        }
        return (TaskbarProgressState::Indeterminate, 0, 0);
    }

    (TaskbarProgressState::NoProgress, 0, 0)
}

pub(crate) enum Transport {
    CycleMode,
    Favorite,
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(f64),
    SeekBy(f64),
    Volume(f64),
    VolumeBy(f64),
    Mode(PlaybackOrderMode),
}

const GPU_IDLE_SUSPEND_DELAY: std::time::Duration = std::time::Duration::from_millis(2000);

/// Pure decision for idle GPU session suspension driven by platform state.
/// Returns true when this tick should ask the platform to release its GPU
/// session and vsync loop.
fn should_suspend_idle_gpu(
    enabled: bool,
    quitting: bool,
    has_open_windows: bool,
    platform_suspended: bool,
    empty_windows_since: &mut Option<std::time::Instant>,
    now: std::time::Instant,
    delay: std::time::Duration,
) -> bool {
    if !enabled || quitting || has_open_windows || platform_suspended {
        *empty_windows_since = None;
        return false;
    }
    match empty_windows_since {
        Some(since) => now.saturating_duration_since(*since) >= delay,
        None => {
            *empty_windows_since = Some(now);
            false
        }
    }
}

fn is_gpu_suspend_disabled_value(val: &std::ffi::OsStr) -> bool {
    let s = val.to_string_lossy();
    s == "1" || s.eq_ignore_ascii_case("true")
}

fn gpu_idle_suspend_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !std::env::var_os("TWILIGHT_GPUI_DISABLE_GPU_SUSPEND")
            .is_some_and(|v| is_gpu_suspend_disabled_value(&v))
    })
}

impl Drop for DesktopSession {
    fn drop(&mut self) {
        if let Some(task) = &self.initialization {
            task.abort();
        }
        if let Some(task) = self.update_auto_task.take() {
            task.abort();
        }
        if let Some(updater) = &self.updater {
            updater.cancel_download();
        }
        if let Some(mut srv) = self.single_instance.take() {
            srv.stop();
        }
        self.tray.stop();
        self.smtc.stop();
        self.hotkeys.stop();
        self.restore_hotkeys.stop();
        self.media_hotkeys.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::hub::provider_downloads::{
        CoreDownloadTask, ProviderDownloadQuality, ProviderDownloadTrackInfo,
    };
    use twilight_win32::updater::AppUpdateProgress;

    #[test]
    fn gpu_idle_suspend_waits_for_delay_and_resets_on_activity() {
        let t0 = std::time::Instant::now();
        let delay = std::time::Duration::from_millis(2000);
        let mut since = None;
        let ms1 = std::time::Duration::from_millis(1);
        let chk = |en, quit, open, susp, s: &mut Option<std::time::Instant>, t| {
            should_suspend_idle_gpu(en, quit, open, susp, s, t, delay)
        };
        assert!(!chk(true, false, false, false, &mut since, t0));
        assert!(!chk(
            true,
            false,
            false,
            false,
            &mut since,
            t0 + delay - ms1
        ));
        assert!(chk(true, false, false, false, &mut since, t0 + delay));
        // Platform declined this attempt: retry backoff restarts from a fresh `since`.
        let retry_at = t0 + delay + std::time::Duration::from_millis(50);
        since = Some(retry_at);
        assert!(!chk(
            true,
            false,
            false,
            false,
            &mut since,
            retry_at + delay - ms1
        ));
        assert!(chk(true, false, false, false, &mut since, retry_at + delay));

        // Suspended on platform: timer clears and stays idle.
        since = Some(t0);
        assert!(!chk(true, false, false, true, &mut since, t0 + delay * 5));
        assert!(since.is_none());

        // Open windows, quitting, or disabled env switch must reset timer.
        for (enabled, quitting, has_open) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            since = Some(t0);
            assert!(!chk(
                enabled,
                quitting,
                has_open,
                false,
                &mut since,
                t0 + delay * 10
            ));
            assert!(since.is_none());
        }
    }

    #[test]
    fn gpu_idle_suspend_resuspends_after_failed_window_open() {
        let t0 = std::time::Instant::now();
        let delay = std::time::Duration::from_millis(2000);
        let mut since = None;
        // Already suspended on platform: nothing to do and timer stays cleared.
        assert!(!should_suspend_idle_gpu(
            true, false, false, true, &mut since, t0, delay
        ));
        assert!(since.is_none());
        // Failed window open after ensure restored GPU: no windows open but platform not suspended.
        let fail_at = t0 + delay * 10;
        assert!(!should_suspend_idle_gpu(
            true, false, false, false, &mut since, fail_at, delay
        ));
        assert_eq!(since, Some(fail_at));
        assert!(should_suspend_idle_gpu(
            true,
            false,
            false,
            false,
            &mut since,
            fail_at + delay,
            delay
        ));
    }

    #[test]
    fn gpu_suspend_disabled_env_value_parsing() {
        assert!(is_gpu_suspend_disabled_value(std::ffi::OsStr::new("1")));
        assert!(is_gpu_suspend_disabled_value(std::ffi::OsStr::new("true")));
        assert!(is_gpu_suspend_disabled_value(std::ffi::OsStr::new("True")));
        assert!(is_gpu_suspend_disabled_value(std::ffi::OsStr::new("TRUE")));
        assert!(!is_gpu_suspend_disabled_value(std::ffi::OsStr::new("0")));
        assert!(!is_gpu_suspend_disabled_value(std::ffi::OsStr::new(
            "false"
        )));
        assert!(!is_gpu_suspend_disabled_value(std::ffi::OsStr::new("")));
    }

    fn sample_download(status: ProviderDownloadStatus, progress: f64) -> CoreDownloadTask {
        CoreDownloadTask {
            id: "dl-1".into(),
            provider_id: "ncm".into(),
            provider_job_id: "job-1".into(),
            track: ProviderDownloadTrackInfo {
                id: "t1".into(),
                title: "Song".into(),
                artist: "Artist".into(),
                album: None,
                cover: None,
            },
            raw_track: serde_json::Value::Null,
            requested_quality: ProviderDownloadQuality::Lossless,
            actual_quality: None,
            quality_verified: false,
            status,
            progress,
            queue_position: None,
            target_path: None,
            file_size: None,
            added_to_library: false,
            error: None,
            warning: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn computes_discord_activity_unix_timestamps_only_while_playing() {
        assert!(
            compute_discord_activity("Track", "Artist", Some("Album"), false, 10.0, 200.0, 1_700_000_050_000)
                .is_none()
        );
        let act = compute_discord_activity(
            "Track",
            "Artist",
            Some("Album"),
            true,
            30.0,
            210.0,
            1_700_000_030_000,
        )
        .expect("playing activity");
        assert_eq!(act.start_time_ms, Some(1_700_000_000_000));
        assert_eq!(act.end_time_ms, Some(1_700_000_210_000));
        assert_eq!(act.album.as_deref(), Some("Album"));
    }

    #[test]
    fn taskbar_progress_prioritizes_updater_then_downloads_then_scan_then_loudness() {
        let mut scan = twilight_core::ScanJobSnapshot::default();
        let idle = compute_taskbar_progress(None, &[], &scan, None);
        assert_eq!(idle, (TaskbarProgressState::NoProgress, 0, 0));

        // Loudness fallback
        let loud = compute_taskbar_progress(None, &[], &scan, Some((5, 20)));
        assert_eq!(loud, (TaskbarProgressState::Normal, 5, 20));

        // Active scan overrides loudness
        scan.state = ScanJobState::Running;
        scan.progress.checked_files = 3;
        scan.progress.total_files = 10;
        let scan_res = compute_taskbar_progress(None, &[], &scan, Some((5, 20)));
        assert_eq!(scan_res, (TaskbarProgressState::Normal, 3, 10));

        // Provider download overrides scan
        let dls = vec![sample_download(ProviderDownloadStatus::Downloading, 0.5)];
        let dl_res = compute_taskbar_progress(None, &dls, &scan, Some((5, 20)));
        assert_eq!(dl_res, (TaskbarProgressState::Normal, 500, 1000));

        // AppUpdate download overrides provider downloads
        let upd = AppUpdateSnapshot {
            progress: AppUpdateProgress {
                phase: AppUpdateProgressPhase::Downloading,
                received_bytes: 250,
                total_bytes: 1000,
                ..Default::default()
            },
            ..Default::default()
        };
        let upd_res = compute_taskbar_progress(Some(&upd), &dls, &scan, Some((5, 20)));
        assert_eq!(upd_res, (TaskbarProgressState::Normal, 250, 1000));
    }

    #[test]
    #[cfg(windows)]
    fn taskbar_anchor_gating_excludes_toolwindow_anchors() {
        let toolwindow_anchor =
            AfterglowAnchorWindow::spawn(false).expect("spawn WS_EX_TOOLWINDOW anchor");
        assert!(toolwindow_anchor.hwnd().is_some());
        assert_eq!(
            resolve_taskbar_hwnd(None, toolwindow_anchor.hwnd(), false),
            None,
            "WS_EX_TOOLWINDOW anchor (anchor_has_taskbar == false) must never resolve a taskbar HWND"
        );

        let taskbar_anchor =
            AfterglowAnchorWindow::spawn(true).expect("spawn minimize taskbar anchor");
        let taskbar_hwnd = taskbar_anchor.hwnd().expect("minimize anchor hwnd");
        assert_eq!(
            resolve_taskbar_hwnd(None, Some(taskbar_hwnd), true),
            Some(taskbar_hwnd)
        );
        assert_eq!(
            resolve_taskbar_hwnd(Some(0x1234), Some(taskbar_hwnd), false),
            Some(HWND(0x1234 as _))
        );
    }
}

#[cfg(feature = "visual-tests")]
pub(crate) fn submit_receiver_media_button(rt:&TwilightRuntime,key:&SmtcButton,done:impl FnOnce(twilight_core::CoreResult<()>)+Send+'static)->bool{
    use twilight_core::hub::CastTransportCommand as C;
    if !rt.app().playback().is_managed_cast(){return false}
    let cmd=match key{SmtcButton::Play=>C::Play,SmtcButton::Pause=>C::Pause,SmtcButton::Stop=>C::End,SmtcButton::Next=>C::Next(true),SmtcButton::Previous=>C::Previous(true),SmtcButton::FastForward=>C::Seek(rt.app().playback().snapshot().clock.position+10.),SmtcButton::Rewind=>C::Seek((rt.app().playback().snapshot().clock.position-10.).max(0.))};
    rt.submit_managed_cast(cmd,done)
}
