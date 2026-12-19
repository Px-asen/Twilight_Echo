//! Full production Twilight Echo GPUI controller (`TwilightDesktopApp`),
//! integrating `TwilightRuntime` (`twilight-core`), all 18 `NavigationPageTarget` routes,
//! all 26 modal dialogs + `CommandPalette`, live audio/visualizer telemetry,
//! `twilight-win32` desktop integrations, secondary companion windows,
//! and the 32-scene `--screenshot-tour` state driver.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[path = "audio_commands.rs"]
pub(crate) mod audio_commands;
use audio_commands::Command as AudioCommand;
use crate::desktop_session::{SessionCommand, SessionContext};
use crate::library_projection::{
    CoverResolver, playlist_row_source, populate_library, queue_source, row_source,
};
use crate::scan_projection::project_scan;
#[path = "album_actions.rs"]
mod album_actions;
#[path = "album_rating_controller.rs"]
mod album_rating_controller;
#[path = "recording_personal_controller.rs"]
mod recording_personal_controller;
#[cfg(feature="visual-tests")] #[path="playback_surface_probe.rs"] pub mod playback_surface_probe;
#[cfg(feature="visual-tests")] #[path="host_panel_motion_probe.rs"] pub mod host_panel_motion_probe;
#[cfg(feature="visual-tests")] #[path="opra_motion_probe.rs"] mod opra_motion_probe;
#[cfg(feature="visual-tests")] #[path="zone_page_probe.rs"] pub mod zone_page_probe;
#[cfg(feature="visual-tests")] #[path="dsp_knob_probe.rs"] mod dsp_knob_probe;
#[cfg(feature="visual-tests")] #[path="library_health_probe.rs"] pub mod library_health_probe;
#[cfg(feature="visual-tests")] #[path="remote_management_probe.rs"] mod remote_management_probe;
#[cfg(feature="visual-tests")] #[path="music_focus_probe.rs"] mod music_focus_probe;
#[cfg(feature="visual-tests")] #[path="offline_migration_probe.rs"] mod offline_migration_probe;
#[cfg(feature="visual-tests")] #[path="advanced_css_probe.rs"] mod advanced_css_probe;
#[cfg(feature="visual-tests")] #[path="html_experience_probe.rs"] mod html_experience_probe;
#[cfg(feature="visual-tests")] #[path="drawer_motion_probe.rs"] pub mod drawer_motion_probe;
#[cfg(feature="visual-tests")] #[path="navigation_data_probe.rs"] pub mod navigation_data_probe;
#[cfg(feature="visual-tests")] #[path="navigation_motion_probe.rs"] pub mod navigation_motion_probe;
#[cfg(feature="visual-tests")] #[path="settings_file_probe.rs"] pub mod settings_file_probe;
#[path="settings_file_controller.rs"] mod settings_file_controller;
#[path="personal_backup_controller.rs"]
mod personal_backup_controller;
#[path = "eq_library_controller.rs"]
mod eq_library_controller;
pub(crate) use eq_library_controller::activate_eq_desktop;
#[path="opra_controller.rs"] mod opra_controller;
#[path = "dsp_rack_controller.rs"]
mod dsp_rack_controller;
#[path = "metadata_consent_controller.rs"]
mod metadata_consent_controller;
#[path="artist_profile_routing.rs"] mod artist_profile_routing;
#[path="compact_bar_controller.rs"] pub(crate) mod compact_bar_controller;
#[path="provider_routing.rs"] mod provider_routing;
#[path="signal_controller.rs"] mod signal_controller;
#[path="audio_recovery_controller.rs"] mod audio_recovery_controller;
#[path="output_deck_controller.rs"] mod output_deck_controller;
#[path="dsp_deck_controller.rs"] mod dsp_deck_controller;
#[path="import_routing.rs"] mod import_routing;
#[path="manual_members.rs"] mod manual_members;
#[path="rhine_controller.rs"] mod rhine_controller;
#[path="rhine_window.rs"] mod rhine_window;
#[path="rhine_console.rs"] mod rhine_console;
#[path="rhine_host_services.rs"] mod rhine_host_services;
#[path="rhine_library_bridge.rs"] mod rhine_library_bridge;
#[path="sdk_collection.rs"] mod sdk_collection;
#[cfg(feature="visual-tests")] pub use sdk_collection::probe as sdk_collection_probe;
#[path="rhine_audio.rs"] mod rhine_audio;
#[cfg(feature="visual-tests")] #[path="rhine_runtime_probe.rs"] pub mod rhine_runtime_probe;
#[cfg(feature="official-provider-tests")] #[path="rhine_services_probe.rs"] pub mod rhine_services_probe;
#[path="queue_playlist_controller.rs"] mod queue_playlist_controller;
#[cfg(feature="visual-tests")] #[path="queue_entries_probe.rs"] pub mod queue_entries_probe;
#[cfg(feature="visual-tests")] #[path="search_controls_probe.rs"] pub mod search_controls_probe;
#[cfg(feature="visual-tests")] #[path="manual_members_probe.rs"] pub mod manual_members_probe;
#[path="onboarding_controller.rs"]
mod onboarding_controller;
#[path="welcome_controller.rs"] mod welcome_controller;
pub(crate) use onboarding_controller::reduced_motion;
#[path="background_assets.rs"]pub(crate) mod background_assets;
#[path="mini_preferences.rs"] pub(crate) mod mini_preferences;
#[path="bar_preferences.rs"]mod bar_preferences;
#[path="bar_editor.rs"]pub(crate) mod bar_editor;
#[path = "network_controller.rs"]
mod network_controller;
#[path = "shell_notices.rs"]
pub(crate) mod shell_notices;
#[path="powerpulse_panel.rs"] pub mod powerpulse_panel;
#[path = "release_controller.rs"]
mod release_controller;
#[path = "search_controller.rs"]
mod search_controller;
#[path = "search_removal.rs"]
mod search_removal;
#[path="saved_main_window.rs"] pub mod saved_main_window;
#[path = "provider_library/track_info.rs"]
mod provider_track_info;
#[path = "search_local_detail.rs"]
mod search_local_detail;
#[path = "task_archive_controller.rs"]
mod task_archive_controller;
#[path = "versions_controller.rs"]
mod versions_controller;
#[path = "appearance_controller.rs"]
pub(crate) mod appearance_controller;
#[cfg(feature = "visual-tests")]
#[path = "appearance_studio_probe.rs"]
pub mod appearance_studio_probe;
#[path = "dsp_workspace_controller.rs"]
pub(crate) mod dsp_workspace_controller;
#[path = "local_actions_controller.rs"]
pub(crate) mod local_actions_controller;
pub use local_actions_controller::{
    PreservedLocalCredit, restore_local_non_primary_credits, snapshot_local_non_primary_credits,
};
#[path="home_signal_controller.rs"] mod home_signal_controller;
#[path="removal_overlay.rs"] mod removal_overlay;
#[cfg(all(windows,feature="visual-tests"))]
#[path="people_search_probe.rs"] pub mod people_search_probe;
#[path="library_removal.rs"] pub(crate) mod library_removal;
#[path="genre_browse_controller.rs"] mod genre_browse_controller;
#[path="music_focus_controller.rs"] mod music_focus_controller;
#[path = "echo_panel.rs"] mod echo_panel;
#[cfg(feature="visual-tests")]
#[path="echo_panel_probe.rs"] pub mod echo_panel_probe;
#[path = "plugin_route.rs"] mod plugin_route;
#[cfg(feature="visual-tests")] #[path="plugin_route_probe.rs"] pub mod plugin_route_probe;
#[cfg(feature="visual-tests")] #[path="plugin_precision_probe.rs"] pub mod plugin_precision_probe;
#[path = "plugins_controller.rs"]
pub(crate) mod plugins_controller;
#[path = "settings_controller.rs"]
pub(crate) mod settings_controller;
#[cfg(feature="visual-tests")]
#[path="genre_browse_probe.rs"] pub mod genre_browse_probe;
#[cfg(all(windows,feature="visual-tests"))]
#[path="volume_dial_probe.rs"] pub mod volume_dial_probe;
#[cfg(feature="visual-tests")]
#[path="folder_browse_probe.rs"] pub mod folder_browse_probe;
#[cfg(feature="visual-tests")] #[path="local_import_probe.rs"] pub mod local_import_probe;
#[path="online_catalog.rs"] mod online_catalog;
#[cfg(feature="visual-tests")] #[path="online_catalog_probe.rs"] pub mod online_catalog_probe;
#[cfg(feature = "visual-tests")]
#[path = "genre_workspace_probe.rs"]
pub mod genre_workspace_probe;
#[cfg(feature = "visual-tests")]
#[path = "personal_backup_probe.rs"]
pub mod personal_backup_probe;
#[cfg(feature="visual-tests")]
#[path="zone_lifecycle_probe.rs"] pub mod zone_lifecycle_probe;
#[cfg(feature = "visual-tests")]
#[path = "lyrics_settings_probe.rs"]
pub mod lyrics_settings_probe;
#[cfg(all(target_os="windows", feature="visual-tests"))]
#[path = "task_archive_loudness_probe.rs"]
pub mod task_archive_loudness_probe;
#[cfg(feature = "visual-tests")]
#[path = "settings_navigation_probe.rs"]
pub mod settings_navigation_probe;
#[cfg(feature="visual-tests")]
#[path = "settings_hotkeys_probe.rs"]
pub mod settings_hotkeys_probe;
#[cfg(feature = "visual-tests")]
#[path = "playback_settings_probe.rs"]
pub mod playback_settings_probe;
#[cfg(feature = "visual-tests")]
#[path = "recording_rating_probe.rs"]
pub mod recording_rating_probe;
#[cfg(feature="official-provider-tests")]
#[path="official_bili_probe.rs"] pub mod official_bili_probe;
#[cfg(all(target_os="windows",feature="official-provider-tests"))]
#[path="provider_qr_probe.rs"] pub mod provider_qr_probe;
#[cfg(feature="official-provider-tests")] #[path="nas_workflow_probe.rs"] pub mod nas_workflow_probe;
#[cfg(feature="official-provider-tests")] #[path="download_output_probe.rs"] pub mod download_output_probe;
#[cfg(feature="official-provider-tests")] #[path="official_qishui_probe.rs"] pub mod official_qishui_probe;
#[cfg(all(target_os="windows",feature="visual-tests"))]
#[path="selfhost_provider_probe.rs"] pub mod selfhost_provider_probe;
#[cfg(all(target_os="windows",feature="official-provider-tests"))]
#[path="official_ncm_probe.rs"] pub mod official_ncm_probe;
#[cfg(all(target_os="windows",feature="official-provider-tests"))]
#[path="provider_collection_probe.rs"] pub mod provider_collection_probe;
#[path="wallpaper_movie.rs"] mod wallpaper_movie;
#[cfg(feature="visual-tests")] #[path="playing_credits_probe.rs"] pub mod playing_credits_probe;
#[cfg(feature="visual-tests")] #[path="default_home_probe.rs"] pub mod default_home_probe;
#[cfg(feature="visual-tests")] #[path="builtins_probe.rs"] pub mod builtins_probe;
#[cfg(feature="visual-tests")] #[path="compact_bar_probe.rs"] pub mod compact_bar_probe;
#[cfg(feature="visual-tests")] #[path="chrome_probe.rs"] pub mod chrome_probe;
#[cfg(feature="visual-tests")] #[path="keyboard_probe.rs"] pub mod keyboard_probe;
#[cfg(feature="visual-tests")] #[path="remote_settings_probe.rs"] pub mod remote_settings_probe;
#[cfg(feature="visual-tests")] #[path="collection_grids_probe.rs"] pub mod collection_grids_probe;
#[cfg(feature="visual-tests")] #[path="live_route_probe.rs"] pub mod live_route_probe;
#[cfg(feature="visual-tests")] #[path="analytics_probe.rs"] pub mod analytics_probe;
#[cfg(feature="visual-tests")] #[path="catalog_table_probe.rs"] pub mod catalog_table_probe;
#[cfg(feature="visual-tests")] #[path="recent_main_probe.rs"] pub mod recent_main_probe;
#[cfg(feature="visual-tests")] #[path="radio_page_probe.rs"] pub mod radio_page_probe;
#[cfg(feature="visual-tests")] #[path="podcast_page_probe.rs"] pub mod podcast_page_probe;
#[cfg(feature="official-provider-tests")] #[path="wallpaper_probe.rs"] pub mod wallpaper_probe;
#[cfg(feature="official-provider-tests")] #[path="playlist_bridge_probe.rs"] pub mod playlist_bridge_probe;
#[path = "window_integrations_controller.rs"]
pub(crate) mod window_integrations_controller;
pub(crate) use window_integrations_controller::{CompanionWindows, live_mini_snapshot};
#[cfg(feature = "visual-tests")]
#[path = "companion_transport_probe.rs"]
pub mod companion_transport_probe;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, Render, TitlebarOptions,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, div, px, size,
};
use search_local_detail::{HistoryEntry, LocalDetailTarget};
use tracing::{info, warn};
use twilight_core::library_view::LibraryView;
use twilight_core::tae::types::{EqBand as TaeEqBand, OutputStageStatus, PlaybackInfo};

#[path = "audio_presentation.rs"]
mod audio_presentation;
use twilight_core::twilight_db::library::{
    LibraryQuery, LibrarySort, SortDirection,
};
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::{
    AppCorePaths, CommandPaletteContext, CoreRuntimeInfo, PlaybackOrderMode,
    PlaybackTransportState, ScanMode, TwilightRuntime,
};
use twilight_pages::dialogs::{
    DialogKind, DialogsAction, DialogsActions, DialogsHostView, PlaylistDialogMode,
};
use twilight_pages::local_pages::{
    LibraryDetailSection, LocalPageRoute, LocalPagesAction, LocalPagesActions, LocalPagesView,
    PlaylistCardItem, SongListDisplayMode,
};
use twilight_pages::playing_music::{
    PlayingMusicAction, PlayingMusicActions, PlayingMusicView,
};
use twilight_shell::hub_pages::{
    LoginAction, LoginActions, LoginPageModel, LoginPageView, NetworkProfileItem,
    NetworkSourcesAction, NetworkSourcesActions, NetworkSourcesPageModel, NetworkSourcesPageView,
    PluginAction, PluginActions, PluginPageModel, PluginPageView, RadioPodcastAction,
    RadioPodcastActions, RadioPodcastPageModel, RadioPodcastPageView, RadioStationItem,
    RhineLabAction, RhineLabActions, RhineLabArchiveModel, RhineLabArchiveView, RhineTone,
    StreamingAction, StreamingActions, StreamingPageModel, StreamingPageView, StreamingTab,
    ZoneDeviceCard, ZoneKind, ZonesAction, ZonesActions, ZonesPageModel, ZonesPageView,
};
use twilight_shell::player_bar::PlayerBarMode;
use twilight_shell::title_bar::TitleBarTool;
use twilight_shell::view_model::{
    PageDockActionItem, PlayModeKind, QueueRowViewModel, ShellAction, ShellActions, ShellViewModel,
};
use twilight_shell::{AppShellView, ResolvedShellGeometry};
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{ThemeMode, ThemeTone};
use twilight_ui::ActiveThemeState;
use twilight_ui::workspaces::settings_workspace::{
    GeneralSettingsCommand, LibraryScanCommand, MusicMetadataCommand, WindowLifecycleCommand,
};
use twilight_ui::workspaces::{
    AppearanceCameraPose, AppearancePageView, AppearancePartId, AppearanceWorkspaceActions,
    AppearanceWorkspaceModel, AppearanceWorkspaceTab, AudioWorkspaceTab, AudioWorkspaceView,
    DspNodeKind, DspNodeView, DspWorkspaceActions, DspWorkspaceModel, EqBandModel, EqMode,
    SettingsPageActions, SettingsPageModel, SettingsPageView, SettingsSectionKey,
    compute_composite_response,
};
use twilight_windows::common::{
    LogicalRect, MiniPlayerCommand, MiniPlayerPlayMode, MiniPlayerStateSnapshot, extract_win32_hwnd,
};
use twilight_windows::desktop_lyrics::{
    DesktopLyricsTransportAction, DesktopLyricsWindow,
};
use twilight_windows::dynamic_island::{
    DynamicIslandCallbacks, DynamicIslandConfig, DynamicIslandLyricLine, DynamicIslandWindow,
};
use twilight_windows::mini_player::{MiniPlayerCallbacks, MiniPlayerSettings, MiniPlayerWindow,InlineMiniEditor};

use crate::capture::{capture_hwnd_raw_to_png, extract_window_hwnd};
use crate::screenshot_tour::{
    EXTRA_TOUR_SCENES, TOUR_SCENES, TourCaptureTarget, TourSceneId, TourSceneSpec,
};
use crate::seed::{
    SeededStateBundle, TourCoverAssets, build_palette_pages_for, build_production_state_bundle,
    build_seeded_state_bundle,
};

pub const MAIN_WINDOW_WIDTH_PX: f32 = 1495.0;
pub const MAIN_WINDOW_HEIGHT_PX: f32 = 883.0;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PresentationCheckpoint {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    page: String,
    tool: Option<TitleBarTool>,
    menu_open: bool,
    section: SettingsSectionKey,
    mini: bool,
    lyrics: bool,
    maximized: bool,
    #[serde(default,rename="fullScreen")] fullscreen:bool,
}

impl PresentationCheckpoint {
    pub fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            && self.width > 0.
            && self.height > 0.
    }
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    HomeSignalRead(Result<serde_json::Value,String>),
    CoverColorReady(String, Option<u32>),
    PlayingLyricsReady(u64,String,usize,Result<Box<twilight_core::ResolvedTrackLyricsSession>,String>),
    PlayingLyricsLoading(u64,String,usize),
    LyricEditor(crate::lyric_editor::Signal),
    LyricDeck(crate::lyric_deck::Signal),
    ArtistProfile(crate::artist_profile_controller::Signal),
    ProviderLibrary(crate::provider_library::Signal),
    ProviderAccounts(crate::provider_accounts::Signal),
    DiscoveryPage(crate::discovery_pages::Signal),
    CloudLibrary(crate::cloud_library::Signal),
    SavedPlaylistPlaybackFinished(u64,Result<(),String>),
    AggregateLabels(String,std::collections::BTreeMap<String,String>),
    StreamingSearchFinished(u64, Result<crate::search_page::Page, String>),
    LocalSearchPlaybackFinished(u64, Result<(), String>),
    StreamingCommandFinished(u64, bool, Result<String, String>),
    SearchRemovalFinished(u64, search_removal::Outcome),
    StreamingDetailFinished(
        u64,
        Result<
            (
                twilight_core::CollectionDetail,
                Vec<twilight_shell::hub_pages::StreamingTrackItem>,
                crate::search_page::MetadataLinks,
            ),
            String,
        >,
    ),
    PaletteSearchFinished(u64, Result<crate::command_palette::SearchPage, String>),
    PalettePlaylistsFinished(u64, Result<Vec<twilight_pages::command_palette::Row>, String>),
    PaletteCommandFinished(u64, Result<(), String>),
    RuntimeError(String),
    ReceiverTransportChanged(Result<(),String>),
    AudioCommandFinished(audio_commands::Receipt),
    RuntimeRecovered,
    ProviderRegistryReady,
    OpenAssociatedFiles(Vec<twilight_win32::window_ops::AssociatedFileEntry>),
    AssociatedAudioEnqueued(Result<(), String>),
    EnsureActiveTool(TitleBarTool),
    ProfileRouteChanged,
    ExternalImport(crate::external_import::Signal),
    RetryRuntime,
    Shell(ShellAction),
    RhineWindow(rhine_window::Command),
    SdkCollection(sdk_collection::Command),
    RhineConsole(rhine_console::Command),
    Local(LocalPagesAction),
    TrackContextReady(
        u64,
        f32,
        f32,
        Result<Arc<crate::library_context::TrackContext>, String>,
    ),
    TrackContextFinished {
        command: String,
        selection_lease: u64,
        result: Result<(), String>,
    },
    PlaylistCreated(u64, Result<String, String>),
    ShelfPinFinished(Result<bool,String>),
    SignalAvailability(Result<bool,String>),
    OutputDeckReady(Box<Result<(twilight_shell::hifi_output::Deck,bool),String>>),
    SignalSwitched(Result<(),String>),
    DspDeckSaved(Result<(),String>),
    PlaylistMutationFinished(
        u64,
        twilight_core::twilight_db::playlist_lifecycle::PlaylistMutation,
        Result<String, String>,
    ),
    PlaylistPlaybackFinished(Result<(), String>),
    AlbumAction(album_actions::AlbumEvent),
    AlbumRating(bool, Box<album_rating_controller::RatingEvent>),
    AlbumPreference(bool, Box<album_rating_controller::PreferenceEvent>),
    AlbumTags(Box<album_rating_controller::TagEvent>),
    Versions(Box<versions_controller::Event>),
    Release(Box<release_controller::Event>),
    Archive(Box<task_archive_controller::Event>),
    ArchiveIdentity(Box<release_controller::Event>),
    QueueUndoFinished {
        queue_id: String,
        revision: u64,
        result: Result<(), String>,
    },
    QueueRowEdited { queue_id: String, result: Result<(), String> },
    WorkspaceFinished {
        request: u64,
        result: Result<
            (
                twilight_core::twilight_db::queue_workspace::Snapshot,
                Option<twilight_core::playback::WorkspaceRestoreResult>,
                String,
            ),
            String,
        >,
    },
    PlaylistMigrationFinished(Result<(), String>),
    ArtistIdentityLoaded {
        artist_id: String,
        request: u64,
        result: Result<twilight_pages::artist_identity::ArtistIdentityModel, String>,
    },
    NavigationSaved(Result<twilight_core::navigation::NavigationPagePreferences, String>),
    Playing(PlayingMusicAction),
    Dialogs(DialogsAction),
    Streaming(StreamingAction),
    Login(LoginAction),
    RadioPodcast(RadioPodcastAction),
    RadioResult(Box<RadioPodcastPageModel>,Option<String>,Option<network_controller::PodcastNoticeEvent>,Option<network_controller::RadioDraft>),
    RadioDirectory(u64,Result<Vec<twilight_shell::hub_pages::RadioBrowserResult>,String>),
    Network(NetworkSourcesAction),
    NetworkResult(Box<network_controller::NetworkResultView>),
    ZoneResult(u64, Box<ZonesPageModel>),
    Zones(ZonesAction),
    Plugin(PluginAction),
    Rhine(RhineLabAction),
    RhineHostUi(rhine_host_services::UiRequest),
    MiniCommand(MiniPlayerCommand),
    MiniPreferencesChanged,
    BarEdited(bool),
    BarDiscard,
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
    DspRevert,
    DspDropdown(Option<String>),
    DspParams(String, Vec<(String, f64)>),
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
    SettingsTarget(SettingsSectionKey, Option<String>),
    SettingsSearchKey(String),
    SettingsSearchHover(usize),
    SettingsSearch(String),
    GeneralSettings(GeneralSettingsCommand),
    WindowLifecycle(WindowLifecycleCommand),
    SettingsToggleBool(&'static str, bool),
    AddLibraryFolder,
    SetLibraryFolders(Vec<String>),
    RemoveLibraryFolder(String),
    ScanLibrary,
    SetGenreSeparators(String),
    SetSleepDefault(usize, String),
    RequestBpmClear,
    ConfirmBpmClear,
    BpmClearFinished(Result<(),String>),
    RequestLibraryReset(i64),
    ConfirmLibraryReset(i64),
    LibraryResetFinished(Result<twilight_core::twilight_db::library::LibraryResetResult, String>),
    ControlLibraryScan(LibraryScanCommand),
    MusicMetadata(MusicMetadataCommand),
    MetadataPolicy(u64, Result<serde_json::Value, String>),
    MetadataConsent(metadata_consent_controller::Event),
    MetadataLegacyRead(Result<(), String>),
    MetadataLegacyCompleted(Result<twilight_core::twilight_db::legacy_offline::OfflineCatalogReport, String>),
    OnboardingOpen,
    AudioRouteSaved(Result<(),String>),
    OnboardingResult(onboarding_controller::Reply),
    ToggleLibraryDiagnostics,
    OpenDspTool,
    ShowDesktopLyrics(bool),
    ShowMiniPlayer(bool),
    LocalDomainEvent(local_actions_controller::Event),
    WindowDomainEvent(window_integrations_controller::Event),
    DspDomainEvent(dsp_workspace_controller::Event),
    SettingsDomainEvent(settings_controller::Event),
    AppearanceDomainEvent(appearance_controller::Event),
    PluginsDomainEvent(plugins_controller::Event),
    ShellNotices(shell_notices::Event),
    QueuePlaylistSaved { epoch: u64, result: Result<String, String> },
    QueuePlaylist(queue_playlist_controller::Event),
    NcmPlaylistSubmitted {
        is_create: bool,
        result: Result<(), String>,
    },
}

pub type SharedEventQueue = Arc<AppEventQueue>;

#[derive(Default)]
pub struct AppEventQueue {
    pending: Mutex<Vec<AppEvent>>,
    ready: tokio::sync::Notify,
}

impl AppEventQueue {
    pub(crate) fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Vec<AppEvent>>> {
        self.pending.lock()
    }

    fn take_into(&self, events: &mut Vec<AppEvent>) {
        if let Ok(mut pending) = self.lock()
            && !pending.is_empty()
        {
            std::mem::swap(&mut *pending, events);
        }
    }
}

pub(crate) fn push_event(queue: &SharedEventQueue, event: AppEvent) {
    let should_wake = if let Ok(mut guard) = queue.lock() {
        let was_empty = guard.is_empty();
        guard.push(event);
        was_empty
    } else {
        false
    };
    if should_wake {
        queue.ready.notify_one();
    }
}


/// Thread-safe snapshot of models rendered inside `AppShellView::content_renderer`.
#[path="route_motion.rs"] mod route_motion;

pub(crate) struct RenderSharedState {
    command_page:Option<(String,Entity<plugin_route::Page>)>,
    history_motion: (u64, bool),
    pub(crate) event_queue: SharedEventQueue,
    pub(crate) active_page_id: String,
    pub(crate) active_tool: Option<TitleBarTool>,
    pub(crate) playing_page_open: bool,
    pub(crate) inline_mini: Entity<InlineMiniEditor>,
    pub(in crate::app_controller) live_bar: Entity<bar_editor::BarEditor>,
    pub(in crate::app_controller) draft_bar: Entity<bar_editor::BarEditor>,
    pub(in crate::app_controller) bar_preview:bar_preferences::EditorValue,
    pub(crate) appearance_mini:Entity<InlineMiniEditor>,
    pub(crate) local_pages_entity: Entity<LocalPagesView>,
    pub(crate) playing_music_entity: Entity<PlayingMusicView>,
    pub(crate) provider_library: Option<Entity<crate::provider_library::Library>>,
    search_playlist_editor: Option<Entity<crate::provider_library::Library>>,
    pub(crate) imported_id:Option<String>, external_detail:Option<Entity<crate::external_import::Detail>>,
    pub(crate) settings_audio_panels:Option<[Entity<crate::hifi_profiles::OutputExtras>;2]>,
    pub(crate) provider_accounts: Option<Entity<crate::provider_accounts::Accounts>>,
    pub(crate) discovery_pages: Option<Entity<crate::discovery_pages::Pages>>,
    pub(crate) cloud_library: Option<Entity<crate::cloud_library::CloudLibrary>>,
    pub(crate) accounts_open: bool,
    pub(crate) streaming: StreamingPageModel,
    pub(crate) login: LoginPageModel,
    pub(crate) radio_podcast: RadioPodcastPageModel,
    pub(crate) network_sources: NetworkSourcesPageModel,
    pub(crate) zones: ZonesPageModel,
    pub(crate) plugins: PluginPageModel,
    pub(crate) rhine_archive: RhineLabArchiveModel,
    pub(crate) dsp_workspace: DspWorkspaceModel,
    pub(crate) appearance_workspace: AppearanceWorkspaceModel,
    pub(crate) settings_workspace: SettingsPageModel,
    /// The Nova theme editor, shown for 外观 while the Nova look is live.
    pub(crate) nova_studio: Option<Entity<crate::nova_studio::NovaStudio>>,
    /// The user asked for the classic theme workshop from the Nova editor.
    pub(crate) appearance_classic: bool,
}

impl RenderSharedState {
    /// Whether 外观 shows the Nova editor rather than the classic workshop.
    pub(crate) fn nova_studio_shown(&self) -> bool {
        !self.accounts_open
            && !self.playing_page_open
            && self.active_tool == Some(TitleBarTool::Appearance)
            && !self.appearance_classic
            && self.nova_studio.is_some()
            && twilight_ui::nova::live()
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
    pub(crate) removal: library_removal::State,
    removal_return_focus:Option<FocusHandle>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) shell: Entity<AppShellView>,
    pub(crate) local_pages: Entity<LocalPagesView>,
    pub(crate) artist_profile:Entity<crate::artist_profile_controller::Profile>,
    pub(crate) provider_library: Entity<crate::provider_library::Library>,
    pub(crate) external_import:Entity<crate::external_import::Importer>, external_detail:Entity<crate::external_import::Detail>,
    pub(crate) provider_accounts: Entity<crate::provider_accounts::Accounts>,
    pub(crate) discovery_pages: Entity<crate::discovery_pages::Pages>,
    pub(crate) cloud_library: Entity<crate::cloud_library::CloudLibrary>,
    pub(crate) playing_music: Entity<PlayingMusicView>,
    pub(crate) lyric_editor: Option<Entity<crate::lyric_editor::Editor>>,
    pub(crate) lyric_deck:Entity<crate::lyric_deck::Deck>,
    pub(crate) dialogs_host: Entity<DialogsHostView>,
    pub(crate) shared: Arc<Mutex<RenderSharedState>>,
    pub(crate) event_queue: SharedEventQueue,
    pub(crate) runtime: Option<Arc<TwilightRuntime>>,
    pub(in crate::app_controller) dsp_draft: Option<dsp_rack_controller::Draft>,
    pub(in crate::app_controller) dsp_deck:dsp_deck_controller::Controller,
    pub(in crate::app_controller) manual_members:manual_members::MenuState,
    pub(in crate::app_controller) rhine:rhine_controller::State,
    sdk_collection:Option<Entity<sdk_collection::View>>, sdk_focus_pending:bool, sdk_return_focus:Option<gpui::FocusHandle>,
    pub(crate) output_extras:Entity<crate::hifi_profiles::OutputExtras>,
    pub(crate) output_extras_open:bool,
    pub(crate) output_extras_watching:bool,
    pub(crate) settings_audio_visible:bool,
    pub(crate) scan_updates: Option<tokio::sync::watch::Receiver<twilight_core::ScanJobSnapshot>>,
    pub(crate) catalog_updates:
        Option<tokio::sync::watch::Receiver<twilight_core::catalog_index::CatalogIndexStatus>>,
    pub(crate) audit_path: Option<PathBuf>,
    pub(crate) last_audit: String,
    pub(crate) library_view: Option<Arc<Mutex<LibraryView>>>,
    pub(crate) playlist_view: Option<Arc<twilight_core::twilight_db::playlist_view::PlaylistSnapshot>>,
    pub(crate) track_context: Option<Arc<crate::library_context::TrackContext>>,
    pub(crate) track_context_request: u64,
    pub(crate) playing_lyrics:crate::playing_lyrics::LoadSlot,
    pub(crate) movie:crate::playing_movie::Owner,
    pub(crate) cinema:crate::playing_movie::chrome::CinemaChrome,
    pub(crate) lyric_read_task:Option<gpui::Task<Result<(),tokio::task::JoinError>>>,
    pub(in crate::app_controller) album_actions: album_actions::AlbumActionState,
    pub(in crate::app_controller) album_rating: album_rating_controller::RatingState,
    recording_personal:recording_personal_controller::State,
    pub(in crate::app_controller) inspector_rating: album_rating_controller::RatingState,
    pub(in crate::app_controller) album_preview: release_controller::PreviewState,
    pub(in crate::app_controller) versions: versions_controller::State,
    pub(in crate::app_controller) release: release_controller::State,
    pub(in crate::app_controller) archive: task_archive_controller::State,
    pub(in crate::app_controller) consent: metadata_consent_controller::State,
    pub(in crate::app_controller) wizard:onboarding_controller::State,
    pub(in crate::app_controller) welcome:welcome_controller::State,
    pub(crate) playlist_create_tracks: Vec<twilight_core::twilight_db::library::TrackRecord>,
    pub(crate) playlist_edit_target: Option<String>,
    pub(crate) playlist_create_request: u64,
    pub(crate) playlist_create_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) workspace_request: u64,
    pub(crate) workspace_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) palette_request: u64,
    pub(crate) palette_playlists_request: u64,
    pub(crate) palette_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) palette_song_page: Option<Arc<twilight_core::SongSearchPage>>,
    pub(in crate::app_controller) network_session: network_controller::NetworkSession,
    pub(crate) search_request: u64,
    pub(crate) search_sources: Vec<crate::search_page::SourceChoice>,
    pub(crate) search_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    search_removal_hidden: Option<(u64, Vec<String>)>,
    pub(crate) search_song_page: Option<Arc<twilight_core::SongSearchPage>>,
    pub(crate) search_collections: Option<Arc<twilight_core::CollectionSearchPage>>,
    pub(crate) search_detail: Option<Arc<twilight_core::CollectionDetail>>,
    pub(crate) search_detail_offsets: Vec<usize>,
    pub(in crate::app_controller) search_metadata_origins: Vec<search_controller::metadata::Origin>,
    pub(crate) runtime_error: Option<String>,
    pub(in crate::app_controller) notice_store: shell_notices::NoticeStore,
    audio_presentation: Option<audio_presentation::AudioPresentation>,
    audio_commands: audio_commands::AudioCommands,
    audio_lane: Arc<audio_commands::AudioLane>,
    audio_presentation_suspended: bool,
    spectrum_lease_active: bool,
    spectrum_presented: bool,
    observed_output_stage: Option<OutputStageStatus>,
    last_output_stage_poll: Option<Instant>,
    cast_playback_info: Option<PlaybackInfo>,
    last_cast_info_poll: Option<Instant>,
    pub(crate) active_track_index: usize,
    pub(crate) seed_bundle: SeededStateBundle,
    pub(crate) tour_covers: TourCoverAssets,
    pub(crate) _tour_temp_guard: TourTempGuard,
    pub(crate) is_tour_mode: bool,
    pub(in crate::app_controller) search_library_target: Option<LocalDetailTarget>,
    pub(in crate::app_controller) history_back: Vec<HistoryEntry>,
    pub(in crate::app_controller) history_forward: Vec<HistoryEntry>,
    last_browser_history: [Option<std::time::Instant>; 2],
    pub(crate) muted_restore_volume: Option<f64>,
    pub(crate) theme_mode: ThemeMode,
    pub(crate) preset_id: BuiltInThemePresetId,
    pub(crate) mini_player_win: Option<WindowHandle<MiniPlayerWindow>>,
    pub(crate) desktop_lyrics_win: Option<WindowHandle<DesktopLyricsWindow>>,
    pub(crate) dynamic_island_win: Option<WindowHandle<DynamicIslandWindow>>,
    pub(crate) island_wave_energies: [f32; 6],
    island_spectrum_analyzer: Option<twilight_windows::apple_wave::SpectrumAnalyzer>,
    last_island_spectrum_at: Option<Instant>,
    pub(crate) main_display:Option<gpui::DisplayId>,
    home_signal:home_signal_controller::Domain,
    pub(crate) last_tick: Instant,
    pub(crate) last_telemetry_poll: Instant,
    projected_entry: Option<twilight_core::twilight_db::queue::QueueEntryView>,
    projected_snapshot: Option<Arc<serde_json::Value>>,
    projected_has_duration: bool,
    projected_settings: Option<Arc<twilight_core::AppSettings>>,
    projected_artwork_revision: Option<u64>,
    pub(crate) last_loudness_progress: Option<(usize, usize)>,
    pub(crate) cached_waveform_peaks: Option<(Option<String>, String, Vec<f32>)>,
    pub(crate) last_artwork_revision:u64,
    pub(crate) saved_playlist_epoch:u64,
    pub(crate) saved_playlist_cancel:Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) local_domain: local_actions_controller::DomainState,
    online_catalog: online_catalog::State,
    pub(crate) window_domain: window_integrations_controller::DomainState,
    pub(crate) dsp_domain: dsp_workspace_controller::DomainState,
    pub(crate) settings_domain: settings_controller::DomainState,
    pub(crate) appearance_domain: appearance_controller::DomainState,
    pub(crate) plugins_domain: plugins_controller::DomainState,
    queue_playlist: queue_playlist_controller::State,
    queue_save_epoch: u64,
    pub(crate) ncm_playlist_draft: Option<twilight_core::ncm_playlists::Draft>,
    pub(crate) ncm_playlist_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Drop for TwilightDesktopApp {
    fn drop(&mut self) {
        self.rhine.live.store(false,std::sync::atomic::Ordering::Release);
        if let Some(f)=&self.saved_playlist_cancel{f.store(true,std::sync::atomic::Ordering::Release);}
        if let Some(c) = &self.ncm_playlist_cancel {
            c.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(cancel) = &self.search_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(cancel) = &self.palette_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(cancel) = &self.workspace_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
    }
}

fn play_mode_kind(mode: PlaybackOrderMode) -> PlayModeKind {
    match mode {
        PlaybackOrderMode::Sequential => PlayModeKind::Sequential,
        PlaybackOrderMode::ListLoop => PlayModeKind::ListLoop,
        PlaybackOrderMode::Repeat => PlayModeKind::RepeatOne,
        PlaybackOrderMode::Shuffle => PlayModeKind::Shuffle,
        PlaybackOrderMode::Heart => PlayModeKind::Heart,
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
        if tour_out_dir.is_some() {
            ActiveThemeState::update_global(cx, |theme| {
                theme.set_preset(BuiltInThemePresetId::TwilightEchoDefault);
                theme.set_mode(ThemeMode::Dark, true);
            });
        }
        let theme_mode = ActiveThemeState::global(cx).mode;
        let preset_id = match ActiveThemeState::global(cx).selection {
            twilight_theme::ThemeSelection::Builtin { id } => id,
            _ => BuiltInThemePresetId::TwilightEchoDefault,
        };

        let is_tour_mode = tour_out_dir.is_some();
        let pid = std::process::id();
        let temp_tour_dir = is_tour_mode.then(|| {
            std::env::temp_dir().join(format!("twilight-gpui-tour-{pid}-{}", now_epoch_ms()))
        });

        let tour_covers = temp_tour_dir
            .as_ref()
            .map(|dir| TourCoverAssets::generate_in(&dir.join("covers")).unwrap_or_default())
            .unwrap_or_default();
        let mut bundle = if is_tour_mode {
            build_seeded_state_bundle(&tour_covers)
        } else {
            build_production_state_bundle()
        };
        let event_queue: SharedEventQueue = Arc::default();
        let context = (!is_tour_mode)
            .then(|| cx.try_global::<SessionContext>().cloned())
            .flatten();
        let runtime = context.as_ref().and_then(|context| context.runtime.clone());
        let locale = runtime.as_ref().map(|rt| rt.app().resolved_locale()).unwrap_or_default();
        let event_queue = context
            .as_ref()
            .map(|context| context.events.clone())
            .unwrap_or(event_queue);
        let mut runtime_error = context
            .as_ref()
            .and_then(|context| context.startup_error.clone());
        if let Some(rt) = &runtime {
            if let Err(error) = populate_library(rt, &mut bundle.local_pages) {
                runtime_error = Some(format!("读取曲库失败：{error}"));
            }
            settings_controller::project_settings(rt, &mut bundle.settings_workspace);
            bundle.local_pages.home_page_mode = rt.app().settings().snapshot().home_page_mode;
        }

        let local_pages = {
            let q = event_queue.clone();
            let model = bundle.local_pages.clone();
            cx.new(|_| {
                let mut view=LocalPagesView::new(
                    model,
                    LocalPagesActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Local(a.clone()));
                    }),
                );
                view.online_runtime=runtime.clone();
                if let Some(rt)=&runtime{
                    let covers=crate::library_projection::CoverResolver::new(rt);
                    view.online_artwork=Some(Arc::new(move|row,size|{
                        let origin=covers.provider_reference(row,&["coverSmallSource","coverSmall","coverSource","cover","coverUrl","picUrl"])?;
                        covers.display(&origin,size)
                    }));
                }
                view.playlist_artwork=runtime.as_ref().map(|r|r.artwork().clone());
                view
            })
        };

        let playing_music = {
            let q = event_queue.clone();
            let model = bundle.playing_music.clone();
            cx.new(|_| {
                let mut page=PlayingMusicView::new(
                    model,
                    PlayingMusicActions::with_handler(move |a| {
                        push_event(&q, AppEvent::Playing(a.clone()));
                    }),
                );page.stage.loader=Some(Arc::new(crate::cover_accent::fluid_cover));page.stage.material_loader=Some(Arc::new(crate::playing_material::render));page
            })
        };

        let dialogs_host = {
            let q = event_queue.clone();
            let model = bundle.dialogs.clone();
            let palette_pages = build_palette_pages_for(locale);
            let palette_ctx = CommandPaletteContext {
                translator: Some(twilight_core::Translator::new(locale)),
                ..Default::default()
            };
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

        let mini_preferences = runtime
            .as_ref()
            .and_then(|r| mini_preferences::parsed(&r.app().settings().snapshot()).ok())
            .unwrap_or_default();
        let inline_callbacks =
            mini_preferences::editor_callbacks(runtime.clone(), event_queue.clone());
        let appearance_mini=cx.new(|_|InlineMiniEditor::new(mini_preferences.clone(),inline_callbacks.clone()));
        let inline_mini = cx.new(|_| InlineMiniEditor::new(mini_preferences, inline_callbacks));
        let live_bar=cx.new(|_|bar_editor::BarEditor::new(runtime.clone(),event_queue.clone(),false));
        let draft_bar=cx.new(|_|bar_editor::BarEditor::new(runtime.clone(),event_queue.clone(),true));
        draft_bar.update(cx,|v,_|v.attach_mini(appearance_mini.clone()));
        let bar_preview=draft_bar.read(cx).value.clone();
        let q=event_queue.clone();
        let provider_library=cx.new(|_|crate::provider_library::Library::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::ProviderLibrary(s)))));
        let q=event_queue.clone();
        let provider_accounts=cx.new(|_|crate::provider_accounts::Accounts::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::ProviderAccounts(s)))));
        let q=event_queue.clone();
        let discovery_pages=cx.new(|cx|crate::discovery_pages::Pages::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::DiscoveryPage(s))),cx));
        let q=event_queue.clone();
        let cloud_library=cx.new(|_|crate::cloud_library::CloudLibrary::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::CloudLibrary(s)))));
        let q=event_queue.clone();let artist_profile=cx.new(|_|crate::artist_profile_controller::Profile::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::ArtistProfile(s)))));
        if !is_tour_mode && runtime.is_some(){local_pages.update(cx,|p,_|p.artist_profile_panel=Some(artist_profile.clone().into()));artist_profile.update(cx,|p,_|p.attach_pages(local_pages.downgrade()));}
        let q=event_queue.clone();
        let import_signal:Arc<dyn Fn(crate::external_import::Signal)+Send+Sync>=Arc::new(move|v|push_event(&q,AppEvent::ExternalImport(v)));
        let external_import=cx.new(|_|crate::external_import::Importer::new(runtime.clone(),import_signal.clone()));
        if !is_tour_mode && runtime.is_some(){external_import.update(cx,|v,cx|v.start_background(cx));}
        let service=external_import.read(cx).service();
        let external_detail=cx.new(|_|crate::external_import::Detail::new(service,import_signal));
        if !is_tour_mode{dialogs_host.update(cx,|h,_|h.external_import=Some(external_import.clone().into()));}
        let settings_audio_panels=(!is_tour_mode && runtime.is_some()).then(||{
            let q=event_queue.clone();let changed:Arc<dyn Fn()+Send+Sync>=Arc::new(move||push_event(&q,AppEvent::ProfileRouteChanged));
            [cx.new(|_|crate::hifi_profiles::OutputExtras::presets(runtime.clone(),changed.clone())),
             cx.new(|_|crate::hifi_profiles::OutputExtras::managed(runtime.clone(),changed))]
        });
        let shared = Arc::new(Mutex::new(RenderSharedState {
            command_page:None,
            history_motion: (0, false),
            settings_audio_panels,
            imported_id:None,external_detail:(!is_tour_mode).then(||external_detail.clone()),
            provider_library: (!is_tour_mode).then(||provider_library.clone()),
            search_playlist_editor: None,
            provider_accounts: (!is_tour_mode).then(||provider_accounts.clone()),
            cloud_library: (!is_tour_mode).then(||cloud_library.clone()),
            discovery_pages: (!is_tour_mode).then(||discovery_pages.clone()), accounts_open:false,
            inline_mini,live_bar,draft_bar,bar_preview,appearance_mini,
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
            nova_studio: None,
            appearance_classic: false,
        }));
        if !is_tour_mode {
            let studio_bar = cx.new(|_| bar_editor::BarEditor::new(runtime.clone(), event_queue.clone(), false));
            let weak_shared = Arc::downgrade(&shared);
            let classic_rt = runtime.clone();
            let open_classic: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
                if let Some(shared) = weak_shared.upgrade()
                    && let Ok(mut g) = shared.lock()
                {
                    g.appearance_classic = true;
                    // The Nova editor saves the background and now-playing stage straight to
                    // settings; an untouched classic draft picks them up so saving there later
                    // does not put the old ones back.
                    if !g.appearance_workspace.dirty
                        && let Some(rt) = classic_rt.as_ref()
                    {
                        let s = rt.app().settings().snapshot();
                        let m = &mut g.appearance_workspace;
                        m.draft.app_background = s.app_background.clone();
                        m.now_playing_background = match s.now_playing_background {
                            twilight_core::NowPlayingBackground::Fluid => "fluid",
                            twilight_core::NowPlayingBackground::Blur => "blur",
                            twilight_core::NowPlayingBackground::Solid => "solid",
                        }
                        .to_string();
                        m.now_playing_fluid_speed = s.now_playing_fluid.speed;
                        m.now_playing_audio_reactive = s.now_playing_fluid.audio_reactive;
                    }
                }
                cx.refresh_windows();
            });
            let studio = cx.new(|_| crate::nova_studio::NovaStudio::new(runtime.clone(), studio_bar, open_classic));
            if let Ok(mut g) = shared.lock() {
                g.nova_studio = Some(studio);
            }
            let weak_shared = Arc::downgrade(&shared);
            cx.set_global(twilight_ui::nova::OpenNovaStudio(std::rc::Rc::new(move |cx| {
                if let Some(shared) = weak_shared.upgrade()
                    && let Ok(mut g) = shared.lock()
                {
                    g.appearance_classic = false;
                }
                cx.refresh_windows();
            })));
        }

        let runtime_info = CoreRuntimeInfo::default();
        let mut shell_model = ShellViewModel::default();
        shell_model.window.width = MAIN_WINDOW_WIDTH_PX;
        shell_model.window.height = MAIN_WINDOW_HEIGHT_PX;
        shell_model.window.scroll_behind_caption = false;
        shell_model.liquid_glass_chrome =
            cx.global::<ActiveThemeState>().liquid_glass.playbar_enabled;
        shell_model.menu_open = false;
        shell_model.active_page_id = "local-home".into();
        shell_model.locale = locale;
        shell_model.pages = crate::navigation_projection::project_catalog(
            &runtime
                .as_ref()
                .map(|runtime| runtime.app().settings().snapshot().navigation_pages)
                .unwrap_or_default(),
            &Default::default(),
            locale,
        );
        shell_model.active_route_title = page_title_for_id("local-home", &shell_model).into();
        shell_model.expanded_groups = Vec::new();
        for page in shell_model.pages.iter().filter(|page| {
            page.visible && matches!(page.id.as_str(), "analytics" | "radio" | "network")
        }) {
            if let Some(group) = &page.group_id
                && !shell_model.expanded_groups.contains(group)
            {
                shell_model.expanded_groups.push(group.clone());
            }
        }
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
        if let Some(ctx) = context.as_ref() {
            let debug_host = ctx.debug_session.clone();
            let q_notice = event_queue.clone();
            shell_view.set_debug_session_notice_builder(Some(Arc::new(
                move |show_player_bar, window, cx| {
                    crate::debug_session_controller::build_debug_session_notice_element(
                        &debug_host,
                        &q_notice,
                        show_player_bar,
                        window,
                        cx,
                    )
                },
            )));
        }

        let q=event_queue.clone();
        let lyric_deck=cx.new(|_|crate::lyric_deck::Deck::new(runtime.clone(),Arc::new(move|s|push_event(&q,AppEvent::LyricDeck(s)))));
        shell_view.hifi_lyrics=Some(lyric_deck.clone().into());
        let q=event_queue.clone();
        let output_extras=cx.new(|_|crate::hifi_profiles::OutputExtras::new(runtime.clone(),Arc::new(move||push_event(&q,AppEvent::ProfileRouteChanged))));
        if !is_tour_mode && runtime.is_some(){shell_view.output_extras=Some(output_extras.clone().into());}
        let shell = cx.new(|_| shell_view);
        provider_library.update(cx, |page, _| page.attach_shell(shell.downgrade()));
        discovery_pages.update(cx, |page, _| page.attach_shell(shell.downgrade()));
        lyric_deck.update(cx,|d,_|d.shell=Some(shell.downgrade()));

        let initial_track_index = bundle.shell_queue.current_index.unwrap_or(0);
        if std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE").is_some()
            && std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
        {
            cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        }
        let mut app = Self {
            focus_handle: cx.focus_handle(),
            shell,
            local_pages,
            artist_profile,provider_library,provider_accounts,discovery_pages,cloud_library,external_detail,external_import,
            playing_music,
            lyric_editor:None,lyric_deck,
            dialogs_host,
            shared,
            event_queue: event_queue.clone(),
            runtime,
            dsp_draft: None,
            dsp_deck:Default::default(),
            manual_members:Default::default(),
            rhine:Default::default(), sdk_collection:None,sdk_focus_pending:false,sdk_return_focus:None,
            output_extras,output_extras_open:false,output_extras_watching:false,settings_audio_visible:false,
            scan_updates: None,
            catalog_updates: None,
            audit_path: std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE")
                .filter(|_| std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some())
                .map(PathBuf::from),
            last_audit: String::new(),
            library_view: None,
            playlist_view: None,
            track_context: None,
            track_context_request: 0,
            playing_lyrics:Default::default(),lyric_read_task:None,movie:Default::default(),cinema:Default::default(),
            album_actions: Default::default(),
            album_rating: Default::default(),
            inspector_rating: Default::default(),
            recording_personal:Default::default(),
            album_preview: Default::default(),
            versions: Default::default(),
            release: Default::default(),
            archive: Default::default(),
            consent: Default::default(),
            wizard:Default::default(),
            welcome:Default::default(),
            playlist_create_tracks: Vec::new(),
            playlist_edit_target: None,
            playlist_create_request: 0,
            workspace_request: 0,
            palette_request: 0,
            palette_playlists_request: 0,
            palette_cancel: None,
            palette_song_page: None,
            network_session: Default::default(),
            search_request: 0,
            search_sources: vec![
                crate::search_page::SourceChoice::builtin("all", "全部音源"),
                crate::search_page::SourceChoice::builtin("local", "本地音乐"),
            ],
            search_cancel: None,
            search_removal_hidden: None,
            search_song_page: None,
            search_collections: None,
            search_detail: None,
            search_detail_offsets: Vec::new(),
            search_metadata_origins: Vec::new(),
            workspace_cancel: None,
            playlist_create_cancel: None,
            runtime_error: None,
            notice_store: Default::default(),
            audio_presentation: None,
            audio_commands: audio_commands::AudioCommands::after(
                context.as_ref().map_or(0, |context| context.audio_lane.latest()),
            ),
            audio_lane: context.as_ref().map(|context| context.audio_lane.clone()).unwrap_or_default(),
            audio_presentation_suspended: false,
            spectrum_lease_active: false,
            spectrum_presented: false,
            observed_output_stage: None,
            last_output_stage_poll: None,
            cast_playback_info: None,
            last_cast_info_poll: None,
            active_track_index: initial_track_index,
            seed_bundle: bundle,
            tour_covers,
            _tour_temp_guard: TourTempGuard(temp_tour_dir),
            is_tour_mode,
            search_library_target: None,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            last_browser_history: [None; 2],
            removal: Default::default(),
            removal_return_focus:None,
            muted_restore_volume: None,
            theme_mode,
            preset_id,
            mini_player_win: None,
            desktop_lyrics_win: None,
            dynamic_island_win: None,
            island_wave_energies: [0.0; 6],
            island_spectrum_analyzer: None,
            last_island_spectrum_at: None,
            main_display:window.display(cx).map(|d|d.id()),
            home_signal:Default::default(),
            last_tick: Instant::now(),
            last_telemetry_poll: Instant::now(),
            projected_entry: None,
            projected_snapshot: None,
            projected_has_duration: false,
            projected_settings: None,
            projected_artwork_revision: None,
            last_loudness_progress: None,
            cached_waveform_peaks: None,
            last_artwork_revision:0,saved_playlist_epoch:0,saved_playlist_cancel:None,
            local_domain: Default::default(),
            online_catalog: Default::default(),
            window_domain: Default::default(),
            dsp_domain: Default::default(),
            settings_domain: Default::default(),
            appearance_domain: Default::default(),
            plugins_domain: Default::default(),
            queue_playlist: Default::default(),
            queue_save_epoch: 0,
            ncm_playlist_draft: None,
            ncm_playlist_cancel: None,
        };

        if !is_tour_mode {
            cx.observe_window_bounds(window,|app,w,cx|{app.main_display=w.display(cx).map(|d|d.id());}).detach();
            app.hydrate_appearance_from_runtime(cx);
            cx.observe_window_appearance(window,|app,w,cx|{
                let dark=matches!(w.appearance(),gpui::WindowAppearance::Dark|gpui::WindowAppearance::VibrantDark);
                if cx.global::<ActiveThemeState>().system_is_dark!=dark{
                    ActiveThemeState::update_global(cx,|t|t.system_is_dark=dark);
                    let sel = cx.global::<ActiveThemeState>().selection.clone();
                    let prof = cx.global::<ActiveThemeState>().user_profile.clone();
                    app.apply_theme_selection(sel, prof, app.theme_mode, app.shell.read(cx).model.menu_open, cx);
                    cx.notify();
                }
            }).detach();
            app.refresh_library_view(cx);
            let first_run=app.runtime.as_ref().is_some_and(|rt|{let s=rt.app().settings().snapshot();!s.onboarding_completed&&s.library_folders.is_empty()});
            app.sync_frontend_edition(cx);
            // The welcome comes first on a fresh install and hands over to the wizard itself.
            let welcome=app.startup_welcome(first_run,window,cx);
            if first_run{if !welcome{app.open_onboarding(cx);}}
            else if app.runtime.as_ref().is_some_and(|rt|matches!(rt.app().settings().snapshot().startup_home_page,twilight_core::settings::StartupHomePage::Streaming)){app.navigate_to_page("streaming-home",cx);}
            if context.as_ref().is_some_and(|s|s.claim_startup_experience()) {
                app.plugins_domain.startup=app.runtime.as_ref().and_then(|rt|{
                    let s=rt.app().settings().snapshot();
                    (s.onboarding_completed||!s.library_folders.is_empty()).then_some(s.startup_experience).flatten()
                });
            }
        }
        app.sync_shell_chrome(cx);
        app.install_global_notice_bus(cx);
        app.sync_cast_deck_bridge(cx);
        if let Some(err) = runtime_error {
            app.report_error(err, cx);
        }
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
            app.focus_welcome(window, cx);
        }
        app
    }

    fn spawn_background_ticker(&self, window: &mut Window, cx: &mut Context<Self>) {
        let eq = self.event_queue.clone();
        cx.spawn_in(window, async move |weak_app, cx| {
            let interval = Duration::from_millis(50);
            let mut next_tick = cx.background_executor().timer(interval);
            let mut events = Vec::new();
            loop {
                let tick = tokio::select! {
                    () = &mut next_tick => true,
                    () = eq.ready.notified() => false,
                };
                eq.take_into(&mut events);
                let keep_going = weak_app
                    .update_in(cx, |app, win, cx| {
                        let had_events = !events.is_empty();
                        for ev in events.drain(..) {
                            app.dispatch_app_event(ev, win, cx);
                        }
                        if tick {
                            app.tick_live_state(win, cx);
                        }
                        if had_events {
                            cx.notify();
                        }
                    })
                    .is_ok();

                if !keep_going {
                    break;
                }
                if tick {
                    next_tick = cx.background_executor().timer(interval);
                } else {
                    // Dispatch may enqueue more work. Give GPUI a turn before
                    // draining it, even when the next wake is already pending.
                    tokio::task::yield_now().await;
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
                lp.model.total_library_duration_sec =
                    self.seed_bundle.local_pages.total_library_duration_sec;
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
                menu_open = true;
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
            }
            TourSceneId::Plugins => {
                menu_open = true;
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
                    lp.model.total_library_duration_sec = 0.0;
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

    pub(crate) fn handle_browser_history(&mut self, forward: bool, at: std::time::Instant, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let model = &self.shell.read(cx).model;
        if self.dialogs_host.read(cx).model.active_dialog.is_some()
            || !(if forward { model.can_go_forward } else { model.can_go_back }) {
            return false;
        }
        // A single side button can deliver both XBUTTONUP and WM_APPCOMMAND.
        let last = &mut self.last_browser_history[usize::from(forward)];
        if last.is_some_and(|prev| at.max(prev).duration_since(at.min(prev)) < Duration::from_millis(80)) {
            return false;
        }
        *last = Some(at);
        self.handle_shell_action(if forward { ShellAction::NavigateForward } else { ShellAction::NavigateBack }, window, cx);
        true
    }

    pub(crate) fn sync_shell_chrome(&mut self, cx: &mut Context<Self>) {
        let locale = self.runtime.as_ref().map(|r| r.app().resolved_locale()).unwrap_or_default();
        if self.shell.read(cx).model.locale != locale {
            crate::localization::apply_locale(locale, cx);
            let prefs = self.runtime.as_ref().map(|rt| rt.app().settings().snapshot().navigation_pages).unwrap_or_default();
            let pages = crate::navigation_projection::project_catalog(
                &prefs, &self.dialogs_host.read(cx).model.navigation_editor.catalog, locale,
            );
            self.shell.update(cx, |sh, cx| {
                sh.model.locale = locale;
                sh.model.pages = pages;
                sh.model.active_route_title = page_title_for_id(&sh.model.active_page_id, &sh.model).into();
                cx.notify();
            });
            self.dialogs_host.update(cx, |host, cx| {
                host.palette_context.translator = Some(twilight_core::Translator::new(locale));
                host.palette_pages = build_palette_pages_for(locale);
                cx.notify();
            });
            self.sync_account_badge(cx);
            self.refresh_palette(cx);
        }
        self.sync_search_playlist_capability(cx);
        let (active_page_id, active_tool, playing_open, imported_detail, network_browse, center_pills) = self
            .shared
            .lock()
            .map(|g| {
                (
                    if g.accounts_open {"login".into()} else {g.active_page_id.clone()},
                    if g.accounts_open {None} else {g.active_tool},
                    !g.accounts_open && g.playing_page_open,
                    g.imported_id.is_some(),
                    g.network_sources.browsing_profile_id.is_some(),
                    if !g.accounts_open && g.active_tool == Some(TitleBarTool::Appearance) && !g.nova_studio_shown() { appearance_controller::page_dock(&g.appearance_workspace, locale) } else { vec![] },
                )
            })
            .unwrap_or((
                String::new(),
                None,
                false,
                false,
                false,
                Vec::new(),
            ));

        let is_login = active_page_id == "login" && active_tool.is_none();
        let nova_studio_shown = self.shared.lock().is_ok_and(|g| g.nova_studio_shown());
        let appearance_live_window=active_tool==Some(TitleBarTool::Appearance)&&!nova_studio_shown&&self.shared.lock().is_ok_and(|g|g.appearance_workspace.full_window_preview);
        let hide_player_bar = (playing_open && self.playing_music.read(cx).model.visualizer_open) || is_login
            || !appearance_live_window && !nova_studio_shown && matches!(
                active_tool,
                Some(
                    TitleBarTool::Dsp
                        | TitleBarTool::Appearance
                        | TitleBarTool::Settings
                        | TitleBarTool::Plugins
                )
            )
            ;

        let bar_mode = match twilight_theme::resolve_theme_player_bar_mode(
            Some(&cx.global::<ActiveThemeState>().selection),
            cx.global::<ActiveThemeState>().user_profile.as_ref(),
        ) {
            Some(twilight_theme::PlayerBarMode::Compact) => PlayerBarMode::Compact,
            Some(twilight_theme::PlayerBarMode::Mini) => PlayerBarMode::Mini,
            Some(twilight_theme::PlayerBarMode::Standard) => PlayerBarMode::Standard,
            None => match self.preset_id {
                BuiltInThemePresetId::AuroraReference | BuiltInThemePresetId::ObsidianGlass => {
                    PlayerBarMode::Compact
                }
                _ => PlayerBarMode::Standard,
            },
        };

        let search_back = if active_page_id == "search" {
            self.shared.lock().ok().and_then(|s| crate::search_page::back_action(&s.streaming))
        } else {
            None
        };
        let provider_detail = (matches!(active_page_id.as_str(), "streaming-home" | "discover")
            && self.discovery_pages.read(cx).has_detail())
            || (active_page_id == "library" && self.provider_library.read(cx).has_detail());
        let local = &self.local_pages.read(cx).model;
        let genre_detail = active_page_id == "genres" && local.active_genre.is_some();
        let local_detail = match active_page_id.as_str() {
            "folders" => local.curation.active_folder.is_some(),
            "albums" | "artists" | "playlists" | "aggregate" | "allSongs"
                if local.route == LocalPageRoute::SongList =>
            {
                match local.detail_section {
                    LibraryDetailSection::AlbumDetail => local.selected_album.is_some(),
                    LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                        local.selected_artist.is_some()
                    }
                    LibraryDetailSection::PlaylistDetail => local.selected_playlist.is_some(),
                    _ => false,
                }
            }
            _ => false,
        };
        let secondary_page = !playing_open
            && (is_login || imported_detail || local_detail || provider_detail
                || genre_detail
                || (active_page_id == "network" && network_browse)
                || matches!(search_back, Some(StreamingAction::CloseDetail)));
        let can_back = search_back.is_some()
            || provider_detail
            || genre_detail
            || (active_page_id == "network" && self.network_back_action().is_some())
            || playing_open
            || is_login
            || active_tool.is_some()
            || !self.history_back.is_empty();
        // Like useAppNavigation, a foreground tool owns the current page until dismissed.
        let can_fwd = !is_login && !playing_open && active_tool.is_none()
            && !self.history_forward.is_empty();

        let settings = self.runtime.as_ref().map(|r| r.app().settings().snapshot());
        if let Some(s) = &settings { self.apply_frontend_edition(s.frontend_edition, cx); }
        let page = if playing_open {
            twilight_theme::AppBackgroundPage::Player
        } else if active_tool == Some(TitleBarTool::Settings) {
            twilight_theme::AppBackgroundPage::Settings
        } else if active_page_id.starts_with("streaming") || active_page_id == "login" {
            twilight_theme::AppBackgroundPage::Streaming
        } else {
            twilight_theme::AppBackgroundPage::Local
        };
        let theme_snapshot = cx.global::<ActiveThemeState>().clone();
        let dark = theme_snapshot.tone == ThemeTone::Dark;
        let backdrop = Some(theme_snapshot.resolved_page_background(Some(page)));
        let default_home_ambient_allowed=!backdrop.as_ref().is_some_and(|b|b.custom_background) && !settings.as_ref().is_some_and(|s|s.window_transparency);
        let effect = backdrop.as_ref().map(|b| b.effect).unwrap_or_default();
        let picture = backdrop
            .as_ref()
            .filter(|b| b.has_image)
            .and_then(|b| {
                theme_snapshot.native_asset_url(&b.background.image).or_else(||
                    background_assets::pref_path(self.runtime.as_ref()?, &b.background.image)
                        .map(|p| p.to_string_lossy().into_owned()))
            });
        // As in the Electron player, album art does not choose the metadata ink.
        // Custom page backgrounds replace that artwork stage and own their foreground.
        // The source keys the MV scrim off the per-player data attribute,
        // not the light/dark application theme. Theme-owned artwork uses black.
        let mv_dark_text=backdrop.as_ref().is_some_and(|b|playing_open && b.custom_background && match b.effect.text_tone{
            twilight_theme::BackgroundTextTone::Dark=>true,
            twilight_theme::BackgroundTextTone::Light=>false,
            twilight_theme::BackgroundTextTone::Theme=>twilight_theme::resolve_background_palette(&b.background,if dark {twilight_theme::AppearanceLayerTone::Dark}else{twilight_theme::AppearanceLayerTone::Light}).is_some_and(|p|p.text_tone==twilight_theme::AppearanceLayerTone::Dark),
        });
        let player_background_ink = backdrop.as_ref().filter(|b| playing_open && b.custom_background).map(|b| {
            let vars=twilight_theme::background_css_variables(&b.background,if dark {twilight_theme::AppearanceLayerTone::Dark}else{twilight_theme::AppearanceLayerTone::Light});
            let color=|key:&str|twilight_ui::parse_css_color(&vars[key]).expect("resolved background text is a color");
            (color("--appearance-text"),color("--appearance-muted"))
        });
        let color = backdrop.filter(|b| b.color_override).map(|b| {
            if dark {
                b.background.dark
            } else {
                b.background.light
            }
        });
        let bitmap = self.decode_cached_wallpaper(picture.as_deref());
        let liquid_glass_chrome = theme_snapshot.liquid_glass.playbar_enabled;
        let bar = settings.as_ref().map(bar_preferences::EditorValue::read);
        let system_reduced = onboarding_controller::reduced_motion();
        cx.set_global(twilight_ui::native_style_scope::NativeMediaPreferences{reduced_motion:system_reduced});
        let motion_ms=match settings.as_ref().map(|s|s.motion_preference).unwrap_or_default(){
            twilight_core::MotionPreference::Off=>0,twilight_core::MotionPreference::Reduced=>120,
            twilight_core::MotionPreference::System if system_reduced=>120,_=>280
        };
        if let Ok(mut shared)=self.shared.lock(){shared.appearance_workspace.motion_tier=motion_ms;}
        if self.provider_accounts.read(cx).motion_tier!=motion_ms {
            self.provider_accounts.update(cx,|a,cx|{a.motion_tier=motion_ms;cx.notify()});
        }
        let animate_names=motion_ms>120;
        if cx.try_global::<twilight_ui::name_entry_motion::Policy>().is_none_or(|p|p.0!=animate_names){
            cx.set_global(twilight_ui::name_entry_motion::Policy(animate_names));
        }

        self.dialogs_host.update(cx,|h,_|{h.motion_tier=motion_ms;h.motion_focus_fallback=Some(self.focus_handle.clone());});
        let live_np_backdrop = match theme_snapshot.player_backdrop() {
            twilight_theme::ThemePlayerBackdrop::Fluid => twilight_core::NowPlayingBackground::Fluid,
            twilight_theme::ThemePlayerBackdrop::Image | twilight_theme::ThemePlayerBackdrop::Solid => twilight_core::NowPlayingBackground::Solid,
            _ => twilight_core::NowPlayingBackground::Blur,
        };
        let live_np_fluid = twilight_core::NowPlayingFluidSettings {
            speed: theme_snapshot.now_playing_fluid_speed.clamp(0.25, 2.5),
            audio_reactive: theme_snapshot.now_playing_audio_reactive,
        };
        if let Some(s)=settings.as_ref(){
            self.playing_music.update(cx,|page,_|{
                if self.lyric_editor.is_none() && !self.settings_domain.lyrics.dirty(){page.set_lyric_appearance(twilight_pages::playing_music::LyricsAppearanceSettings::from_stored(s.lyrics_appearance.as_ref()));}
                page.lyric_hint.pending=self.lyric_editor.is_none()&&!s.lyrics_presets.as_ref().and_then(|v|v["introSeen"].as_bool()).unwrap_or(false);
                if playing_open{
                    page.stage.page_background_ink=player_background_ink;
                    page.stage.mv_dark_text=mv_dark_text;
                    page.stage.background_color=color.as_deref().and_then(|c|u32::from_str_radix(c.trim_start_matches('#'),16).ok());
                    page.stage.background_image=picture.clone();
                }
                page.stage.backdrop=live_np_backdrop;page.stage.fluid=live_np_fluid;page.stage.full_motion=motion_ms==280;page.stage.motion_off=motion_ms==0;
            });
        }
        let custom_layout = theme_snapshot.effective_shell_layout().cloned();
        let nav_style_override = theme_snapshot
            .runtime
            .modes
            .navigation
            .as_ref()
            .and_then(|n| n.style)
            .map(twilight_shell::side_menu::side_menu_style_from_theme);
        self.shell.update(cx, |sh, _| {
            sh.default_home_ambient_allowed=default_home_ambient_allowed;
            sh.background_color = color;
            sh.background_image = picture;
            sh.background_bitmap = bitmap;
            sh.background_effect = effect;
            sh.model.custom_layout = custom_layout;
            sh.model.side_menu_style = nav_style_override.unwrap_or_default();
            sh.model.liquid_glass_chrome = liquid_glass_chrome;
            sh.model.appearance_live_window = appearance_live_window;
            sh.model.secondary_page = secondary_page;
            sh.model.window.has_player_bar = !hide_player_bar;
            sh.model.player_bar_mode = bar_mode;
            sh.model.bar_motion_ms=motion_ms;
            sh.model.system_reduced_motion=system_reduced;
            if let Some(b) = bar {b.apply_shell(&mut sh.model, bar_mode);sh.model.player_bar_materials=Some(b.materials);}
            sh.model.can_go_back = can_back;
            sh.model.can_go_forward = can_fwd;
            sh.model.title_center_pills = center_pills;
            sh.sync_ui_metrics();
            sh.sync_liquid_surface_tone_with_theme(Some(&theme_snapshot));
        });
    }

    pub(crate) fn apply_theme_selection(
        &mut self,
        selection: twilight_theme::ThemeSelection,
        user_profile: Option<twilight_theme::ThemeProfileV2>,
        mode: ThemeMode,
        menu_open: bool,
        cx: &mut Context<Self>,
    ) {
        let preset = match &selection {
            twilight_theme::ThemeSelection::Builtin { id } => *id,
            _ => user_profile
                .as_ref()
                .and_then(|p| p.source.as_ref())
                .map(|s| s.preset_id)
                .unwrap_or(self.preset_id),
        };
        self.preset_id = preset;
        self.theme_mode = mode;
        ActiveThemeState::update_global(cx, |theme| {
            if theme.selection != selection {
                theme.clear_workshop();
            }
            theme.selection = selection.clone();
            theme.user_profile = user_profile;
            theme.mode = mode;
            if let Some(rt) = &self.runtime {
                let s = rt.app().settings().snapshot();
                theme.preference_accents = Some([s.light_accent_color, s.dark_accent_color]);
            }
        });
        let tone = cx.global::<ActiveThemeState>().tone;
        let effective = if tone == ThemeTone::Dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.shell.update(cx, |sh, _| {
            sh.model.preset_id = preset;
            sh.model.theme_mode = effective;
            sh.model.menu_open = menu_open;
        });
        self.local_pages.update(cx, |lp, _| {
            lp.model.preset_id = preset;
            lp.model.theme_mode = effective;
        });
        self.playing_music.update(cx, |pm, _| {
            pm.model.theme_mode = effective;
        });
        if let Ok(mut guard) = self.shared.lock() {
            guard.appearance_workspace.selected_preset_id = match &selection {
                twilight_theme::ThemeSelection::Builtin { id } => {
                    twilight_ui::workspaces::appearance_workspace::builtin_preset_source_key(
                        id.as_str(),
                    )
                }
                twilight_theme::ThemeSelection::User { id } => format!("profile:{id}"),
                twilight_theme::ThemeSelection::Plugin {
                    plugin_id,
                    theme_id,
                } => format!("plugin:{plugin_id}:{theme_id}"),
            };
            guard.appearance_workspace.tone = tone;
        }
        self.sync_shell_chrome(cx);
    }

    pub(crate) fn apply_theme_and_menu(
        &mut self,
        preset: BuiltInThemePresetId,
        mode: ThemeMode,
        menu_open: bool,
        cx: &mut Context<Self>,
    ) {
        let change_preset = self.preset_id != preset || self.is_tour_mode;
        if change_preset {
            self.apply_theme_selection(
                twilight_theme::ThemeSelection::Builtin { id: preset },
                None,
                mode,
                menu_open,
                cx,
            );
        } else {
            let cur_sel = cx.global::<ActiveThemeState>().selection.clone();
            let cur_prof = cx.global::<ActiveThemeState>().user_profile.clone();
            self.apply_theme_selection(cur_sel, cur_prof, mode, menu_open, cx);
        }
    }

    pub(crate) fn navigate_to_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if !self.is_tour_mode && page_id=="login"{self.show_accounts(None,false,cx);return}
        self.navigate_page_root(page_id, true, cx);
    }

    pub(crate) fn navigate_page_root(&mut self, page_id: &str, load_root: bool, cx: &mut Context<Self>) {
        if !self.request_appearance_transition(appearance_controller::AppearanceContinuation::Page{id:page_id.into(),load_root},cx){return;}
        self.remember_collection_place(cx);
        self.mount_command_page(page_id,cx);
        self.plugins_domain.startup=None;
        self.plugins_domain.navigation_generation=self.plugins_domain.navigation_generation.wrapping_add(1);
        if !self.is_tour_mode && page_id=="rhine-archive" {self.open_native_rhine(cx);return}
        self.close_native_rhine(cx);
        if self.shell.read(cx).model.active_page_id != page_id {
            self.cancel_library_command();
            self.local_pages.update(cx,|lp,_|{lp.model.catalog_notice.clear();lp.people_search=None;lp.unmount_online_dashboard();});
        }
        if page_id!="allSongs" {self.clear_online_catalog(cx);}
        self.artist_profile.update(cx,|p,cx|p.leave(cx));
        self.close_accounts(cx);
        self.close_imported_detail(cx);
        if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::ExternalPlaylistImport){self.close_importer(cx);}
        self.cancel_saved_playlist(cx);
        self.leave_album_rating(cx);
        self.invalidate_album_actions(cx);
        self.search_library_target = None;

        if page_id != "search" {
            self.cancel_search_work();
            if let Some(editor)=self.shared.lock().ok().and_then(|mut s|s.search_playlist_editor.take()){editor.update(cx,|v,_|v.leave());}
        }
        let dialog = &self.dialogs_host.read(cx).model;
        if page_id != "playlists"
            && dialog.active_dialog == Some(DialogKind::PlaylistAction)
            && dialog.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary
        {
            self.handle_dialog_action(DialogsAction::DismissModal, cx);
        }
        self.dismiss_track_context(cx);
        self.playlist_view = None;
        if let Ok(mut guard) = self.shared.lock() {
            if guard.active_page_id == "radio" && page_id != "radio" {
                guard.radio_podcast.directory_generation += 1;
                guard.radio_podcast.directory_busy = false;
            }
            if page_id!="search" {guard.streaming.search_status.source_open=false;}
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
        if !self.is_tour_mode && (page_id == "recent" || crate::desktop_session::provider_registry_ready(cx)) {
            self.enter_provider_route(page_id,cx);
        } else if !self.is_tour_mode && self.shell.read(cx).model.active_page_id=="recent" {
            self.provider_library.update(cx,|v,_|v.leave());
        }
        if !self.is_tour_mode && page_id == "radio" {
            self.handle_radio_action(RadioPodcastAction::RefreshStations, cx);
        }
        if !self.is_tour_mode && page_id == "network" {
            self.handle_network_action(NetworkSourcesAction::RefreshProfiles, cx);
        }
        if !self.is_tour_mode && page_id == "zones" {
            self.handle_zones_action(ZonesAction::RefreshRemoteStatus, cx);
        }
        if load_root && page_id == "search" && !self.is_tour_mode && crate::desktop_session::provider_registry_ready(cx) {
            self.start_search_page(false, cx);
        }
        self.local_pages.update(cx, |lp, _| {
            lp.model.album_detail_facts = None;
            match page_id {
                "local-home" | "home" => {
                    lp.model.route = LocalPageRoute::Home;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "allSongs" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "albums" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::AlbumGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "artists" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::ArtistGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "folders" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::FolderGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "genres" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.detail_section = LibraryDetailSection::GenreBrowse;
                    lp.model.active_genre = None;
                    lp.model.search_query.clear();
                }
                "personal-ratings" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::PersonalRatings;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "personal-preferences" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::PersonalPreferences;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "music-versions" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::MusicVersions;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "playlists" => {
                    lp.model.route = LocalPageRoute::Playlists;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "recent" => {
                    lp.model.route = LocalPageRoute::RecentPlayback;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "analytics" => lp.model.route = LocalPageRoute::ListeningAnalytics,
                _ => {}
            }
        });
        self.shell.update(cx, |sh, _| {
            sh.model.active_page_id = page_id.into();
            sh.model.active_tool = None;
            sh.model.active_route_title = page_title_for_id(page_id, &sh.model).into();
            sh.model.window.immersive = false;
            if let Some((group, _)) = crate::navigation_projection::group(page_id)
                && !sh.model.expanded_groups.iter().any(|id| id == group)
            {
                sh.model.expanded_groups.push(group.into());
            }
        });
        self.sync_shell_chrome(cx);
        if load_root {
            let grid=match page_id{"allSongs"=>Some(local_actions_controller::CollectionPlace::Tracks),"albums"=>Some(local_actions_controller::CollectionPlace::Albums),"artists"=>Some(local_actions_controller::CollectionPlace::Artists),"folders"=>Some(local_actions_controller::CollectionPlace::Folders),_=>None};
            if let Some(grid)=grid{self.prepare_collection_place(grid,cx);}
        }
        if load_root && page_id=="playlists" {self.refresh_playlist_shelf(cx);}
        if !self.is_tour_mode && page_id == "analytics" {
            self.local_domain.analytics_active = true;
            if let Some(rt) = self.runtime.clone() {
                self.local_pages.update(cx, |lp, cx| {
                    let _ = crate::library_projection::populate_analytics(&rt, &mut lp.model);
                    cx.notify();
                });
            }
            self.refresh_analytics_async(cx);
        }
        if !self.is_tour_mode
            && matches!(
                page_id,
                "personal-ratings" | "personal-preferences" | "music-versions"
            )
        {
            self.refresh_curation_section_data(cx);
        }
        if load_root
            && matches!(
                page_id,
                "allSongs"
                    | "albums"
                    | "artists"
                    | "genres"
                    | "local-home"
                    | "home"
                    | "folders"
                    | "playlists"
                    | "recent"
                    | "personal-ratings"
                    | "personal-preferences"
                    | "music-versions"
            )
        {
            self.refresh_library_view(cx);
            if matches!(page_id,"folders"|"allSongs"){self.settle_collection_place(cx);}
        }
    }

    pub(crate) fn set_active_tool(&mut self, tool: Option<TitleBarTool>, cx: &mut Context<Self>) {
        if !self.request_appearance_leave(tool,cx){return;}
        if self.lyric_editor.is_some(){self.close_lyric_editor(cx);if self.lyric_editor.is_some(){return;}}
        self.dismiss_track_context(cx);
        if tool.is_some(){self.close_accounts(cx);}
        if tool == Some(TitleBarTool::Dsp)
            && !self.is_tour_mode
            && self.dsp_draft.as_ref().is_none_or(|d| !d.dirty())
        {
            self.reload_rack_on_entry(cx);
        }
        if tool==Some(TitleBarTool::Appearance){self.begin_appearance_session(cx);}
        let entering_studio = self.shared.lock().ok().and_then(|mut g| {
            let entering = tool == Some(TitleBarTool::Appearance) && g.active_tool != tool;
            if g.active_tool != tool {
                g.appearance_classic = false;
            }
            entering.then(|| g.nova_studio.clone()).flatten()
        });
        if let Some(studio) = entering_studio {
            studio.update(cx, |s, cx| s.begin(cx));
        }
        if tool == Some(TitleBarTool::Settings) && !self.is_tour_mode {
            self.refresh_settings_projection();
        }
        if let Ok(mut guard) = self.shared.lock() {
            guard.active_tool = tool;
            guard.playing_page_open = false;
        }
        self.shell.update(cx, |sh, _| {
            sh.model.active_tool = tool;
            sh.model.window.immersive = false;
        });
        if !self.is_tour_mode && tool == Some(TitleBarTool::Zones) {
            self.handle_zones_action(ZonesAction::RefreshRemoteStatus, cx);
        }
        self.sync_shell_chrome(cx);
    }

    pub(crate) fn set_playing_page_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if !self.request_appearance_transition(appearance_controller::AppearanceContinuation::Playing(open),cx){return;}
        if open{self.close_accounts(cx);}
        if !open&&self.lyric_editor.is_some(){self.close_lyric_editor(cx);if self.lyric_editor.is_some(){return;}}
        if !open{self.playing_music.update(cx,|p,_|p.stage.lyric_editor_resume=None);}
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
        if !open {self.movie.close();self.playing_music.update(cx,|p,_|{p.mv_surface=None;p.model.mv_enabled=false;p.leave_playing_page()});}
        self.sync_shell_chrome(cx);
    }

    fn dispatch_app_event(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::SdkCollection(action)=>match action {
                sdk_collection::Command::Settings if self.sdk_collection.is_some()=>self.open_rhine_console(Some(rhine_console::Panel::Settings),cx),
                sdk_collection::Command::Exit if self.sdk_collection.is_some()=>{self.sdk_collection=None;self.set_active_tool(None,cx);if let Some(f)=self.sdk_return_focus.take(){f.focus(window,cx)}else{self.focus_handle.focus(window,cx)}cx.notify();},
                _=>{}
            },
            AppEvent::RhineWindow(action) => match action {
                rhine_window::Command::Back if self.sdk_collection.is_some()=>push_event(&self.event_queue,AppEvent::SdkCollection(sdk_collection::Command::Exit)),
                rhine_window::Command::Back => self.request_rhine_exit(cx),
                rhine_window::Command::Minimize => self.handle_shell_action(ShellAction::WindowMinimize, window, cx),
                rhine_window::Command::Maximize => self.handle_shell_action(ShellAction::WindowMaximizeOrRestore, window, cx),
                rhine_window::Command::Close => self.handle_shell_action(ShellAction::WindowClose, window, cx),
            },
            AppEvent::RhineConsole(command) => self.open_rhine_console(match command {
                rhine_console::Command::Open(panel) => Some(panel),
                rhine_console::Command::Close => None,
            }, cx),
            AppEvent::LocalDomainEvent(e) => self.handle_local_domain_event(e, cx),
            AppEvent::WindowDomainEvent(e) => self.handle_window_domain_event(e, window, cx),
            AppEvent::DspDomainEvent(e) => self.handle_dsp_domain_event(e, cx),
            AppEvent::SettingsDomainEvent(e) => self.handle_settings_domain_event(e, window, cx),
            AppEvent::AppearanceDomainEvent(e) => self.handle_appearance_domain_event(e, cx),
            AppEvent::PluginsDomainEvent(e) => {
                let refresh_widgets = matches!(
                    e,
                    plugins_controller::Event::PluginsHydrated { .. }
                        | plugins_controller::Event::ToggleFinished { .. }
                        | plugins_controller::Event::InstallCommitted { .. }
                        | plugins_controller::Event::UninstallFinished { .. }
                        | plugins_controller::Event::UpdateAllFinished(_)
                );
                self.handle_plugins_domain_event(e, cx);
                if refresh_widgets {
                    self.refresh_sidebar_widgets(cx);
                }
            }
            AppEvent::ShellNotices(e) => self.handle_shell_notices_event(e, window, cx),
            e @ (AppEvent::ArtistIdentityLoaded { .. }
            | AppEvent::PlaylistMigrationFinished(_)
            | AppEvent::TrackContextReady(..)
            | AppEvent::TrackContextFinished { .. }
            | AppEvent::ShelfPinFinished(_)
            | AppEvent::PlaylistCreated(..)
            | AppEvent::PlaylistMutationFinished(..)
            | AppEvent::AlbumAction(_)
            | AppEvent::AlbumRating(..)
            | AppEvent::Archive(_)
            | AppEvent::ArchiveIdentity(_)
            | AppEvent::Release(_)
            | AppEvent::Versions(_)
            | AppEvent::AlbumTags(_)
            | AppEvent::AlbumPreference(..)
            | AppEvent::SavedPlaylistPlaybackFinished(..)
            | AppEvent::PlaylistPlaybackFinished(_)
            | AppEvent::AggregateLabels(..)) => self.dispatch_local_event(e, cx),
            e @ (AppEvent::NavigationSaved(_)
            | AppEvent::PaletteSearchFinished(..)
            | AppEvent::PalettePlaylistsFinished(..)
            | AppEvent::PaletteCommandFinished(..)
            | AppEvent::WorkspaceFinished { .. }
            | AppEvent::QueueUndoFinished { .. }
            | AppEvent::QueueRowEdited { .. }
            | AppEvent::PlayingLyricsLoading(..)
            | AppEvent::PlayingLyricsReady(..)
            | AppEvent::CoverColorReady(..)
            | AppEvent::Playing(_)
            | AppEvent::LyricEditor(_)
            | AppEvent::LyricDeck(_)
            | AppEvent::MiniPreferencesChanged
            | AppEvent::MiniCommand(_)
            | AppEvent::LyricsTransport(_)
            | AppEvent::ShowDesktopLyrics(_)
            | AppEvent::ShowMiniPlayer(_)) => self.dispatch_window_event(e, window, cx),
            e @ (AppEvent::ProfileRouteChanged
            | AppEvent::SignalAvailability(_)
            | AppEvent::OutputDeckReady(_)
            | AppEvent::DspDeckSaved(_)
            | AppEvent::SignalSwitched(_)
            | AppEvent::DspSelectTab(_)
            | AppEvent::DspSelectNode(_)
            | AppEvent::DspSelectBand(_)
            | AppEvent::DspSearchOpra(_)
            | AppEvent::DspDropdown(_)
            | AppEvent::DspRevert
            | AppEvent::DspApply
            | AppEvent::DspToggleEnabled(_)
            | AppEvent::DspToggleEq(_)
            | AppEvent::DspSetEqMode(_)
            | AppEvent::DspSetEqPreamp(_)
            | AppEvent::DspUpdateEqBand(..)
            | AppEvent::DspApplyPreset(_)
            | AppEvent::DspToggleNode(..)
            | AppEvent::DspMoveNode(..)
            | AppEvent::DspAddNode(_)
            | AppEvent::DspRemoveNode(_)
            | AppEvent::DspParams(..)
            | AppEvent::DspApplyOpra(_)
            | AppEvent::OpenDspTool) => self.dispatch_dsp_event(e, cx),
            e @ (AppEvent::AudioRouteSaved(_)
            | AppEvent::OnboardingOpen
            | AppEvent::OnboardingResult(_)
            | AppEvent::SettingsTarget(..)
            | AppEvent::SettingsSearchKey(_)
            | AppEvent::SettingsSearchHover(_)
            | AppEvent::SettingsSection(_)
            | AppEvent::SettingsSearch(_)
            | AppEvent::AddLibraryFolder
            | AppEvent::SetLibraryFolders(_)
            | AppEvent::RemoveLibraryFolder(_)
            | AppEvent::ScanLibrary
            | AppEvent::SetSleepDefault(..)
            | AppEvent::SetGenreSeparators(_)
            | AppEvent::RequestBpmClear
            | AppEvent::ConfirmBpmClear
            | AppEvent::BpmClearFinished(_)
            | AppEvent::RequestLibraryReset(_)
            | AppEvent::ConfirmLibraryReset(_)
            | AppEvent::LibraryResetFinished(_)
            | AppEvent::MetadataLegacyRead(_)
            | AppEvent::MetadataLegacyCompleted(_)
            | AppEvent::MetadataConsent(_)
            | AppEvent::MetadataPolicy(..)
            | AppEvent::MusicMetadata(_)
            | AppEvent::ToggleLibraryDiagnostics
            | AppEvent::ControlLibraryScan(_)
            | AppEvent::GeneralSettings(_)
            | AppEvent::WindowLifecycle(_)
            | AppEvent::SettingsToggleBool(..)) => self.dispatch_settings_event(e, window, cx),
            e @ (AppEvent::BarEdited(_)
            | AppEvent::BarDiscard
            | AppEvent::AppearanceTab(_)
            | AppEvent::AppearanceTone(_)
            | AppEvent::AppearancePreset(_)
            | AppEvent::AppearancePart(_)
            | AppEvent::AppearanceDomain(_)
            | AppEvent::AppearanceCoverAccent(_)
            | AppEvent::AppearanceCamera(_)
            | AppEvent::AppearanceUndo
            | AppEvent::AppearanceRedo
            | AppEvent::AppearanceSave) => self.dispatch_appearance_event(e, cx),
            e @ (AppEvent::Plugin(_) | AppEvent::Rhine(_)) => self.dispatch_plugins_event(e, cx),
            AppEvent::RhineHostUi(request) => {
                // The shared handler validates either a live HTML mount or the
                // current Rhine session before performing any UI operation.
                rhine_host_services::handle_ui(self, request, window, cx);
            },
            AppEvent::RuntimeError(error) => self.report_error(error, cx),
            AppEvent::ReceiverTransportChanged(result)=>{
                if let Some(rt) = self.runtime.clone()
                    && let Some(state) = rt.app().playback().try_snapshot()
                {
                    self.project_playback_clock(&rt, &state, false, None, cx);
                }
                if let Err(e)=result{self.report_error(format!("投送操作失败：{e}"),cx);}
                self.sync_cast_deck_bridge(cx);
            },
            AppEvent::AudioCommandFinished(receipt) => {
                if let Some(completion) = self.audio_commands.complete(receipt) {
                    let result = match completion {
                        audio_commands::Completion::Playback(result) => result,
                        audio_commands::Completion::QueueEdit(queue_id, result) => {
                            self.dispatch_window_event(AppEvent::QueueRowEdited { queue_id, result }, window, cx);
                            return;
                        }
                    };
                    match result {
                        Ok(Some(rate)) => self.shell.update(cx, |shell, cx| {
                            shell.model.hifi.playback_rate = rate;
                            cx.notify();
                        }),
                        Ok(None) => {}
                        Err(error) => self.report_error(error, cx),
                    }
                    if let Some(rt) = self.runtime.clone()
                        && let Some(state) = rt.app().playback().try_snapshot()
                    {
                        self.project_playback_clock(&rt, &state, false, None, cx);
                    }
                    self.sync_secondary_windows(cx);
                }
            }
            AppEvent::ExternalImport(sig)=>self.import_signal(sig,window,cx),
            AppEvent::ProviderRegistryReady=>{
                if !self.is_tour_mode{
                    let page=self.shell.read(cx).model.active_page_id.clone();
                    self.enter_provider_route(&page,cx);
                    if page=="recent" {self.provider_library.update(cx,|v,cx|v.refresh_recent(cx));}
                    if page=="search"{self.start_search_page(false,cx);}
                    self.refresh_sidebar_widgets(cx);
                }
            }
            AppEvent::RuntimeRecovered => {
                self.runtime_error = None;
                self.dismiss_runtime_error_notice();
            }
            AppEvent::OpenAssociatedFiles(files) => self.handle_open_associated_files(files, cx),
            AppEvent::AssociatedAudioEnqueued(result) => match result {
                Ok(()) => {
                    if let Some(rt) = self.runtime.clone() {
                        self.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                    }
                }
                Err(error) => self.report_error(format!("打开音频文件失败：{error}"), cx),
            },
            AppEvent::EnsureActiveTool(tool) => self.set_active_tool(Some(tool), cx),
            AppEvent::RetryRuntime => self.retry_runtime(cx),
            AppEvent::Shell(action) => {
                if matches!(&action, ShellAction::QueueAddEntryToPlaylist { .. }) {
                    let trigger = window.focused(cx);
                    self.dialogs_host.update(cx, |host, _| host.queue_playlist_return_focus = trigger);
                }
                self.handle_shell_action(action, window, cx)
            },
            AppEvent::HomeSignalRead(r)=>self.finish_home_signal(r,cx),
            AppEvent::Local(action) => {
                // The activated home control unmounts with its page. Give key events
                // the window root (the renderer body), rather than the vanished button.
                if matches!(action,LocalPagesAction::OpenImportSettings|LocalPagesAction::HomeShelfRoute(_)){window.focus(&self.focus_handle,cx);}
                self.handle_local_action(action,cx);
            },
            AppEvent::StreamingDetailFinished(request, result) => {
                self.finish_search_detail(request, result, cx)
            }
            AppEvent::StreamingSearchFinished(request, result) => {
                self.finish_search_page(request, result, cx)
            }
            AppEvent::LocalSearchPlaybackFinished(request, result) => {
                self.finish_view_play_request(request);
                if request == self.search_request {
                    match result {
                        Ok(()) => {
                            if let Some(rt) = self.runtime.clone() {
                                self.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                            }
                        }
                        Err(error) => self.report_error(format!("播放失败：{error}"), cx),
                    }
                }
            }
            AppEvent::SearchRemovalFinished(request, report) => self.finish_search_removal(request,report,cx),
            AppEvent::StreamingCommandFinished(request, favorites_changed, result) => {
                self.finish_search_command(request, favorites_changed, result, cx)
            }
            AppEvent::Dialogs(DialogsAction::Onboarding(serial,action))=>self.onboarding_action(serial,action,window,cx),
            AppEvent::Dialogs(DialogsAction::Versions(twilight_pages::version_manager::Intent::TrackInfoBackKey)) => {
                let m = &self.dialogs_host.read(cx).model;
                if m.active_dialog == Some(DialogKind::MusicVersions)
                    && m.versions.embedded == Some(twilight_pages::version_manager::EmbeddedHost::TrackInfo)
                    && !self.versions.saving()
                {
                    if self.shell.read(cx).model.can_go_back {
                        self.versions.clear();
                        self.dialogs_host.update(cx, |h, _| h.model.active_dialog = Some(DialogKind::TrackInfo));
                        self.handle_dialog_action(DialogsAction::DismissModal, cx);
                        self.handle_shell_action(ShellAction::NavigateBack, window, cx);
                        window.focus(&self.focus_handle, cx);
                    } else {
                        self.close_embedded_versions(cx);
                    }
                }
            }
            AppEvent::Dialogs(DialogsAction::Archive(g,twilight_pages::dialogs::task_archive::Action::NoticeAction(id))) if id.starts_with("global-notice:")=>{
                if self.dialogs_host.read(cx).model.task_center_open && self.archive.model.generation==g
                    && self.archive.model.notices.iter().any(|r|r.id==id&&r.action_label.is_some()&&!r.action_pending)
                    && let Some(raw)=id.strip_prefix("global-notice:").and_then(|s|s.parse().ok()){
                    self.run_global_notice_action(raw,window,cx);
                }
            }
            AppEvent::Dialogs(action) => {
                let transition_owns_focus = self.dialogs_host.read(cx).motion.mounted();
                let previous_dialog = self.dialogs_host.read(cx).model.active_dialog;
                self.handle_dialog_action(action, cx);
                if !transition_owns_focus && previous_dialog.is_some() && self.dialogs_host.read(cx).model.active_dialog.is_none() {
                    if previous_dialog == Some(DialogKind::QueueAddToPlaylist) {
                        if let Some(trigger) = self.dialogs_host.read(cx).queue_playlist_return_focus.clone() {
                            window.focus(&trigger, cx);
                        }
                    } else if previous_dialog == Some(DialogKind::TrackInfo) {
                        if let Some(trigger) = self.dialogs_host.read(cx).track_info_return_focus.clone() {
                            window.focus(&trigger, cx);
                        }
                    } else {
                        window.focus(&self.focus_handle, cx);
                    }
                }
            }
            AppEvent::ProviderAccounts(signal)=>self.account_event(signal,cx),
            AppEvent::DiscoveryPage(signal)=>self.discovery_event(signal,cx),
            AppEvent::ArtistProfile(signal)=>self.artist_profile_action(signal,cx),
            AppEvent::CloudLibrary(signal)=>self.cloud_event(signal,cx),
            AppEvent::ProviderLibrary(signal)=>match signal {
                crate::provider_library::Signal::Chrome=>self.sync_shell_chrome(cx),
                crate::provider_library::Signal::Movie(id)=>self.show_provider_movie(&id,cx),
                crate::provider_library::Signal::TrackInfo(track)=>self.open_provider_track_info(track,cx),
                crate::provider_library::Signal::HistoryArtist { key, name } => self.handle_local_action(
                    key.map(LocalPagesAction::OpenArtist).unwrap_or(LocalPagesAction::OpenArtistByName(name)), cx),
                crate::provider_library::Signal::ProviderCredit {track, artist}=>self.open_table_credit(track,artist,cx),
                crate::provider_library::Signal::RecentEdit{action,ticket,rows,revision}=>{
                    if !self.provider_library.read(cx).has_recent_selection(&ticket){return;}
                    use crate::provider_library::RecentLocalAction as Action;
                    match action {
                        Action::Loudness=>self.open_loudness_scope(Some(rows.into_iter().map(|r|r.id).collect()),cx),
                        Action::Tags=>self.open_recent_file_tags(rows.into_iter().map(|r|r.id).collect(),revision,cx),
                        Action::Remove|Action::Trash=>self.start_recent_removal(if action==Action::Trash {library_removal::Mode::Trash}else{library_removal::Mode::Library},&rows,ticket,cx),
                    }
                },
                crate::provider_library::Signal::HistoryAlbum { source, track_id }=>{
                    let result=self.runtime.as_ref().map(|rt|rt.app().db().read(|conn|{
                        let mut statement=conn.prepare("SELECT album_key FROM tracks WHERE source=?1 AND id=?2 AND trim(album)<>''")?;
                        let mut rows=statement.query([&source,&track_id])?;
                        Ok(rows.next()?.map(|row|row.get::<_,String>(0)).transpose()?)
                    }));
                    match result {
                        Some(Ok(Some(key)))=>self.handle_local_action(LocalPagesAction::OpenAlbum(key),cx),
                        Some(Err(error))=>self.report_error(error.to_string(),cx),
                        _=>self.report_error("此歌曲已不在曲库中，请刷新后重试".into(),cx),
                    }
                },
                crate::provider_library::Signal::Login=>self.show_accounts(self.provider_library.read(cx).active_provider_id(),false,cx),
                crate::provider_library::Signal::Error(e)=>self.report_error(e,cx),
            },
            AppEvent::Streaming(StreamingAction::PickSearchNcmPlaylist) => self.open_search_playlist_editor(window,cx),
            AppEvent::Streaming(StreamingAction::BatchDeleteLocalSelected) if !self.is_tour_mode => self.confirm_search_removal(window,cx),
            AppEvent::Streaming(action) => self.handle_streaming_action(action, cx),
            AppEvent::Login(action) => self.handle_login_action(action, cx),
            AppEvent::RadioPodcast(action) => self.handle_radio_action(action, cx),
            AppEvent::RadioResult(view,submitted,notice,draft) => self.finish_radio(*view,submitted,notice,draft,cx),
            AppEvent::RadioDirectory(gen_id,rows) => self.finish_radio_directory(gen_id,rows,cx),
            AppEvent::NetworkResult(result) => self.finish_network(*result, cx),
            AppEvent::ZoneResult(generation, result) => self.finish_zones(generation, *result, cx),
            AppEvent::Network(action) => self.handle_network_action(action, cx),
            AppEvent::Zones(action) => self.handle_zones_action(action, cx),
            AppEvent::QueuePlaylistSaved { epoch, result } => self.finish_queue_save_playlist(epoch, result, cx),
            AppEvent::QueuePlaylist(event) => self.handle_queue_playlist_event(event,cx),
            AppEvent::NcmPlaylistSubmitted { is_create, result } => {
                self.finish_ncm_playlist_submitted(is_create, result, cx);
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
            ShellAction::QueueSavePlaylist => self.open_queue_save_playlist_dialog(cx),
            a @ (ShellAction::OpenNavigationEditor
            | ShellAction::QueueUndo { .. }
            | ShellAction::QueueOpenSessions
            | ShellAction::ToggleDesktopLyrics
            | ShellAction::OpenMiniPlayer) => self.handle_window_shell_action(a, cx),
            a @ (ShellAction::DspDeck(_)
            | ShellAction::OpenDspSettings
            | ShellAction::HifiOutput(_)
            | ShellAction::SignalSwitch(..)
            | ShellAction::OpenEqualizer) => self.handle_dsp_shell_action(a, cx),
            ShellAction::TriggerPageDock(action_id) => {
                self.handle_appearance_dock_action(&action_id, window, cx)
            }
            ShellAction::ToggleMenu => {
                self.shell.update(cx, |sh, cx| {
                    if sh.model.allows_primary_navigation() {
                        sh.model.menu_open = !sh.model.menu_open;
                        cx.notify();
                    }
                });
            }
            ShellAction::SelectPage(page_id) => {
                if let Some(rest) = page_id.strip_prefix("plugin-title-btn:") {
                    let (plugin_id, button_id) = rest
                        .split_once(':')
                        .map(|(p, b)| (p.to_string(), Some(b.to_string())))
                        .unwrap_or_else(|| (rest.to_string(), None));
                    self.toggle_or_open_experience_flyout(plugin_id, button_id, None, None, cx);
                    return;
                }
                if !self.request_appearance_transition(appearance_controller::AppearanceContinuation::SidebarPage(page_id.clone()),cx){return;}
                self.history_back.clear();
                self.history_forward.clear();
                self.navigate_to_page(&page_id, cx);
            }
            ShellAction::NavigateBack if self.sdk_collection.is_some()=>{if self.shared.lock().is_ok_and(|s|s.active_tool.is_some()){self.open_rhine_console(None,cx);}else{push_event(&self.event_queue,AppEvent::SdkCollection(sdk_collection::Command::Exit));}},
            ShellAction::NavigateBack => {
                let (playing_open, has_tool) = self
                    .shared
                    .lock()
                    .map(|g| (g.playing_page_open, g.active_tool.is_some()))
                    .unwrap_or((false, false));
                let search_back = self.shared.lock().ok().and_then(|s| {
                    (s.active_page_id == "search")
                        .then(|| crate::search_page::back_action(&s.streaming))
                        .flatten()
                });
                if self.accounts_open(){
                    if !self.provider_accounts.update(cx,|a,cx|a.back(cx)){self.close_accounts(cx);}
                } else if playing_open {
                    self.set_playing_page_open(false, cx);
                } else if has_tool {
                    self.set_active_tool(None, cx);
                } else if let Some(action)=self.network_back_action() {
                    self.handle_network_action(action,cx);
                } else if (self.shared.lock().is_ok_and(|s|s.imported_id.is_some()) && self.external_detail.update(cx,|v,cx|v.back(cx))) || self.artist_profile_back(cx) || self.discovery_pages.update(cx,|v,cx|v.back(cx)) || self.provider_library.update(cx,|v,cx|v.back(cx)) {
                    self.sync_shell_chrome(cx);
                } else if let Some(action) = search_back {
                    self.handle_search_action(&action, cx);
                } else if self.shell.read(cx).model.active_page_id == "genres"
                    && self.local_pages.read(cx).model.active_genre.is_some()
                {
                    self.handle_local_action(
                        LocalPagesAction::SetDetailSection(LibraryDetailSection::GenreBrowse),
                        cx,
                    );
                } else if let Some(prev) = self.history_back.pop() {
                    let current = self.current_history_entry(cx);
                    self.history_forward.push(current);
                    self.visit_history(prev, false, cx);
                }
            }
            ShellAction::NavigateForward => {
                if !self.request_appearance_transition(appearance_controller::AppearanceContinuation::HistoryForward,cx){return;}
                if let Some(next) = self.history_forward.pop() {
                    let current = self.current_history_entry(cx);
                    self.history_back.push(current);
                    self.visit_history(next, true, cx);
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
                self.handle_local_action(
                    LocalPagesAction::Curation(
                        twilight_pages::local_pages::CurationAction::OpenImportDialog,
                    ),
                    cx,
                );
            }
            ShellAction::OpenLogin => {
                self.show_accounts(None,true,cx);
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
            ShellAction::ToggleNotifications => self.toggle_task_archive(cx),
            ShellAction::WindowMinimize => window.minimize_window(),
            ShellAction::WindowMaximizeOrRestore => {
                if window.is_fullscreen() || cfg!(target_os = "macos") { window.toggle_fullscreen(); }
                else { window.zoom_window(); }
            },
            ShellAction::WindowClose => {
                if self.is_tour_mode {
                    window.remove_window();
                } else {
                    crate::desktop_session::request(cx, SessionCommand::CloseMain);
                }
            }
            ShellAction::OpenPlayingPage => self.set_playing_page_open(true, cx),
            ShellAction::TogglePlayingPage=>{let open=!self.shared.lock().is_ok_and(|s|s.playing_page_open);self.set_playing_page_open(open,cx)},
            ShellAction::OpenPlaybackArtist{occurrence,name,native_id}=>self.open_playbar_artist(occurrence,name,native_id,cx),
            ShellAction::ExitPlayingPage => self.set_playing_page_open(false, cx),
            ShellAction::TogglePlayPause => self.toggle_play_pause(cx),
            ShellAction::PreviousTrack => self.step_track(-1, cx),
            ShellAction::NextTrack => self.step_track(1, cx),
            ShellAction::SeekRatio(r) => self.seek_ratio(f64::from(r), cx),
            ShellAction::ToggleFavorite => self.toggle_favorite(cx),
            ShellAction::ToggleOccurrenceFavorite(occurrence) => {
                if let Some(rt)=&self.runtime {
                    let events=self.event_queue.clone();
                    rt.submit_playing_favorite(occurrence, move|result|{if let Err(e)=result{push_event(&events,AppEvent::RuntimeError(e.to_string()))}});
                }else if self.is_tour_mode {self.toggle_favorite(cx);}
            },
            ShellAction::CyclePlayMode => self.cycle_play_mode(cx),
            ShellAction::ToggleVolumeDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.volume_drawer_open = !sh.model.volume_drawer_open;
                    if sh.model.volume_drawer_open { sh.model.queue.open = false; sh.model.hifi.open = false; }
                });
            }
            ShellAction::SetVolume(v) => self.set_volume(f64::from(v), cx),
            ShellAction::StepVolume(steps) => {
                let current = self.shell.read(cx).model.playback.volume;
                self.set_volume(f64::from(((current * 100.).round() + steps as f32).clamp(0., 100.)) / 100., cx);
            }
            ShellAction::SetVolumeUnity => self.set_volume(1.0, cx),
            ShellAction::ToggleMute => self.toggle_user_mute(cx),
            ShellAction::DismissPlaybackDrawers => self.shell.update(cx, |shell,cx|{
                shell.model.volume_drawer_open=false;
                shell.model.queue.open=false;
                shell.model.hifi.open=false;
                cx.notify();
            }),
            ShellAction::ToggleQueueDrawer => {
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.open = !sh.model.queue.open;
                    if sh.model.queue.open {
                        sh.model.volume_drawer_open = false;
                        sh.model.hifi.open = false;
                    }
                });
            }
            ShellAction::QueuePlayEntry(entry_id) => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::JumpToEntry(entry_id), cx);
                    return;
                }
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
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::RemoveEntry(entry_id), cx);
                    return;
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
            ShellAction::QueueAddEntryToPlaylist {queue_id,revision,entry_id} => self.open_queue_playlist(queue_id,revision,entry_id,cx),
            ShellAction::QueueEditEntry { queue_id, revision, entry_id, edit } => {
                if self.runtime.is_none() || self.audio_presentation_suspended || self.shell.read(cx).model.queue.busy {
                    return;
                }
                let action = match edit {
                    twilight_shell::view_model::QueueRowEdit::Play => twilight_core::playback::QueueEntryAction::Play,
                    twilight_shell::view_model::QueueRowEdit::Remove => twilight_core::playback::QueueEntryAction::Remove,
                    twilight_shell::view_model::QueueRowEdit::Duplicate { next } => twilight_core::playback::QueueEntryAction::Duplicate { next },
                    twilight_shell::view_model::QueueRowEdit::MoveBefore(id) => twilight_core::playback::QueueEntryAction::MoveBefore(id),
                    twilight_shell::view_model::QueueRowEdit::MoveBy(delta) => twilight_core::playback::QueueEntryAction::MoveBy(delta),
                };
                self.shell.update(cx,|s,cx| {s.model.queue.busy=true;s.model.queue.error=None;cx.notify();});
                self.submit_audio_command(AudioCommand::EditEntry {
                    queue_id, revision: revision as i64, entry_id, action,
                }, cx);
            }
            ShellAction::QueueClear => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::ClearQueue, cx);
                    return;
                }
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows.clear();
                    sh.model.queue.total = 0;
                    sh.model.queue.current_index = None;
                    sh.model.playback.is_playing = false;
                });
            }
            ShellAction::QueueRefresh => {
                if let Some(runtime) = self.runtime.clone() {
                    self.shell
                        .update(cx, |shell, _| shell.model.queue.error = None);
                    if let Some(state) = runtime.app().playback().try_snapshot() {
                        self.project_playback(&runtime, &state, cx);
                    }
                    return;
                }
                let tracks = self.local_pages.read(cx).model.tracks.clone();
                let active_id = self.shell.read(cx).model.playback.track_id.clone();
                self.shell.update(cx, |sh, _| {
                    sh.model.queue.rows = tracks
                        .iter()
                        .enumerate()
                        .map(|(idx, tr)| QueueRowViewModel {
                            unavailable: false,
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
            ShellAction::ToggleHifiPanel => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.open = !sh.model.hifi.open;
                    if sh.model.hifi.open {
                        sh.model.volume_drawer_open = false;
                        sh.model.queue.open = false;
                    }
                });
                self.sync_dsp_deck(cx);
                self.sync_cast_deck_bridge(cx);
                if self.shell.read(cx).model.hifi.open{if self.shell.read(cx).model.hifi.active_tab==twilight_shell::view_model::HifiPanelTab::Output{self.output_deck_action(twilight_shell::hifi_output::Action::Refresh,cx)}else{self.refresh_signal_capabilities(cx)};self.last_telemetry_poll=Instant::now()-Duration::from_millis(501);}
            }
            ShellAction::RunPlayerExtension{plugin_id,contribution_id} => self.run_player_extension(plugin_id,contribution_id,cx),
            ShellAction::OpenPlaybackSettings => {
                self.shell.update(cx, |sh, _| sh.model.hifi.open = false);
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
                if let Ok(mut state) = self.shared.lock() {
                    let s = &mut state.settings_workspace;
                    s.active_section = SettingsSectionKey::Playback;
                    s.active_anchor = None;
                    s.search_query.clear();
                }
            }
            ShellAction::CyclePlaybackRate => {
                if self.runtime.is_some() {
                    self.submit_audio_command(AudioCommand::CycleRate, cx);
                }
            }
            ShellAction::SleepTimer {
                expected,
                selection,
            } => {
                if let Some(runtime) = self.runtime.clone() {
                    let settings = runtime.app().settings().snapshot();
                    match runtime.app().playback().edit_desktop_sleep_timer(
                        expected.as_ref(),
                        selection,
                        &settings,
                    ) {
                        Ok(state) => self.project_playback(&runtime, &state, cx),
                        Err(e) => self.report_error(format!("睡眠定时器设置失败：{e}"), cx),
                    }
                }
            }
            ShellAction::SelectHifiTab(tab) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.active_tab = tab;
                });
                self.sync_dsp_deck(cx);
                self.sync_cast_deck_bridge(cx);
                if tab==twilight_shell::view_model::HifiPanelTab::Output{self.output_deck_action(twilight_shell::hifi_output::Action::Refresh,cx);}
            }
            ShellAction::ResizeHifiPanel(w) => {
                self.shell.update(cx, |sh, _| {
                    sh.model.hifi.width_px = w; // already constrained against the actual viewport during drag
                });
            }
            ShellAction::TogglePluginFlyout(target) => {
                let (plugin_id, experience_id) = target
                    .split_once(':')
                    .map(|(p, e)| (p.to_string(), Some(e.to_string())))
                    .unwrap_or_else(|| (target, None));
                self.toggle_or_open_experience_flyout(plugin_id, None, experience_id, None, cx);
            }
        }
    }

    pub(crate) fn report_error(&mut self, error: String, cx: &mut Context<Self>) {
        if self.runtime_error.as_ref() != Some(&error) {
            warn!(%error, "desktop operation failed");
            self.runtime_error = Some(error.clone());
            let eq = self.event_queue.clone();
            let req = twilight_ui::overlays::GlobalNoticeRequest::new(
                twilight_ui::overlays::ToastKind::Error,
                error,
            )
            .dedupe_key("runtime-error")
            .sticky(true)
            .fresh(true)
            .action("重试", move |_, _| {
                push_event(&eq, AppEvent::RetryRuntime);
            });
            self.push_global_notice(req, cx);
            cx.notify();
        }
    }

    pub(crate) fn retry_runtime(&mut self, cx: &mut Context<Self>) {
        crate::desktop_session::request(cx, SessionCommand::RetryRuntime);
        self.runtime_error = None;
        self.dismiss_runtime_error_notice();
        self.refresh_library(cx);
    }

    fn handle_open_associated_files(
        &mut self,
        files: Vec<twilight_win32::window_ops::AssociatedFileEntry>,
        cx: &mut Context<Self>,
    ) {
        use twilight_win32::window_ops::AssociatedFileKind;

        if files.is_empty() || self.is_tour_mode {
            return;
        }
        let mut media_entries = Vec::new();
        for entry in files {
            match entry.kind {
                AssociatedFileKind::Audio | AssociatedFileKind::Cue => {
                    media_entries.push(entry);
                }
                AssociatedFileKind::Plugin => {
                    let Some(rt) = self.runtime.clone() else {
                        self.report_error("后台服务尚未就绪，无法安装 .tep 扩展包".into(), cx);
                        continue;
                    };
                    self.set_active_tool(Some(TitleBarTool::Plugins), cx);
                    let eq = self.event_queue.clone();
                    let path = entry.path;
                    gpui_tokio::Tokio::spawn(cx, async move {
                        match rt.preview_tep_install(&path).await {
                            Ok(preview) => {
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(
                                        plugins_controller::Event::InstallPreviewReady {
                                            plugin_id_hint: None,
                                            result: Ok(preview),
                                        },
                                    ),
                                );
                            }
                            Err(plugin_err) => {
                                push_event(
                                    &eq,
                                    AppEvent::PluginsDomainEvent(
                                        plugins_controller::Event::InstallPreviewReady {
                                            plugin_id_hint: None,
                                            result: Err(plugin_err.to_string()),
                                        },
                                    ),
                                );
                            }
                        }
                    })
                    .detach();
                }
                AssociatedFileKind::Theme => {
                    self.set_active_tool(Some(TitleBarTool::Appearance), cx);
                    let res = std::fs::read(&entry.path)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| {
                            twilight_theme::parse_theme_archive_bytes(&bytes)
                                .map_err(|e| e.to_string())
                                .map(|parsed| {
                                    appearance_controller::ThemeImportPayload::UserArchive {
                                        profile: parsed.profile,
                                        assets: parsed.asset_bytes.into_iter().collect(),
                                    }
                                })
                        });
                    push_event(
                        &self.event_queue,
                        AppEvent::AppearanceDomainEvent(
                            appearance_controller::Event::ThemeImported(res),
                        ),
                    );
                }
            }
        }

        if media_entries.is_empty() {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.report_error("后台服务尚未就绪，无法播放音频文件".into(), cx);
            return;
        };
        let expected=rt.app().playback().snapshot();let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let eq_partial = eq.clone();
            let res = tokio::task::spawn_blocking(move || {
                let (items, errors) = build_associated_queue_items_with_errors(&media_entries);
                if items.is_empty() {
                    if !errors.is_empty() {
                        return Err(errors.join("; "));
                    }
                    return Ok(());
                }
                if rt.app().playback().native().is_none() {
                    return Err("音频引擎不可用，无法开始播放".into());
                }
                rt.app()
                    .playback()
                    .play_opened_files(&expected,&items)
                    .map_err(|e| e.to_string())?;
                if !errors.is_empty() {
                    push_event(
                        &eq_partial,
                        AppEvent::RuntimeError(format!(
                            "部分音频文件打开失败：{}",
                            errors.join("; ")
                        )),
                    );
                }
                Ok::<(), String>(())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(&eq, AppEvent::AssociatedAudioEnqueued(res));
        })
        .detach();
    }

    pub(crate) fn project_playback(
        &mut self,
        runtime: &TwilightRuntime,
        state: &twilight_core::PlaybackCoordinatorState,
        cx: &mut Context<Self>,
    ) {
        let covers = CoverResolver::new(runtime);
        let current = state.window.as_ref().and_then(|w| w.current.as_ref());
        self.projected_has_duration = state.clock.duration.is_finite() && state.clock.duration > 0.;
        let display = self.audio_commands.presentation(state, runtime.app().playback().is_managed_cast());
        // Rebind even on duplicate occurrences of one track. Do not query SQLite
        // for a bookmark list on every playback clock tick.
        if cx.try_global::<twilight_shell::player_bar::HifiToolsBridge>().is_none_or(|b|
            b.bookmarks.occurrence_id.as_deref() != current.map(|e| e.entry_id.as_str())
            || b.bookmarks.revision != runtime.app().playback().bookmarks_revision()
        ) {
            self.sync_hifi_tools_bridge(cx);
        }
        self.provider_library.update(cx,|v,cx|v.playback(current.map(|e|(e.track_id.as_str(),e.position)),cx));
        self.discovery_pages.update(cx,|v,cx|v.playback(current.map(|e|(e.track_id.as_str(),e.position)),cx));
        self.cloud_library.update(cx,|v,cx|v.playback(current.map(|e|e.track_id.as_str()),cx));
        let track = current.and_then(|entry| entry.track.as_ref());
        let track_id = current.map(|entry| entry.track_id.clone());
        if self.projected_entry.as_ref() != current {
            self.projected_entry = current.cloned();
            self.projected_snapshot = current.and_then(|entry| entry.snapshot_json.as_deref())
                .and_then(|json| serde_json::from_str(json).ok()).map(Arc::new);
        }
        let snapshot = self.projected_snapshot.clone();
        let (cover_url, revision) = covers.current_cover(track, snapshot.as_deref());
        self.projected_artwork_revision = revision;
        let cover_changed = self.shell.read(cx).model.playback.cover_url != cover_url;
        if cover_changed && let Some(url) = cover_url.clone() {
            let queue = self.event_queue.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                let result = tokio::task::spawn_blocking(move || {
                    let color = crate::cover_accent::dominant_color(&url);
                    (url, color)
                })
                .await;
                if let Ok((url, color)) = result {
                    push_event(&queue, AppEvent::CoverColorReady(url, color));
                }
            })
            .detach();
        }
        let track_changed = self.shell.read(cx).model.playback.track_id != track_id;
        let occurrence_changed = track_changed
            || current.map(|e| &e.entry_id) != self.shell.read(cx).model.queue.selected_entry_id.as_ref();
        // A confirmed play start can change only a recently-played album's order.
        // Read the small revision on transport transitions, not on every presentation tick.
        if state.clock.state == PlaybackTransportState::Playing
            && (occurrence_changed || !self.shell.read(cx).model.playback.is_playing)
            && self.search_library_target.as_ref().is_some_and(|t| {
                t.kind == twilight_core::twilight_db::collection_search::Kind::Albums
            })
            && self.local_pages.read(cx).model.album_view.sort_key
                == twilight_core::twilight_db::album_view::AlbumSort::LastPlayed
        {
            let expected = self
                .library_view
                .as_ref()
                .and_then(|v| v.lock().ok()?.history_revision());
            if let Some(expected) = expected
                && twilight_core::twilight_db::library::get_browse_revision(
                    runtime.app().db(),
                    "albumHistory",
                )
                .is_ok_and(|revision| revision != expected)
            {
                self.refresh_search_library_detail(cx);
            }
        }

        if occurrence_changed {
            // Use the same provider/file/subtrack identity as search rows, not a possibly shared track id.
            let key = snapshot
                .as_ref()
                .and_then(|v| twilight_core::SongSearchPage::row_key(v).ok())
                .or_else(|| {
                    let record = track?;
                    runtime
                        .app()
                        .db()
                        .read(|conn| {
                            twilight_core::twilight_db::music_search::track_data(conn, record)
                                .and_then(|v| twilight_core::SongSearchPage::row_key(&v))
                        })
                        .ok()
                });
            if let Ok(mut shared) = self.shared.lock() {
                shared.streaming.current_playing_track_id = key;
            }
        }
        let text = |key: &str| {
            snapshot
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string()
        };
        let radio_id = snapshot.as_ref().and_then(|s| s["radioStationId"].as_str());
        if let Ok(mut shared) = self.shared.lock() {
            shared.radio_podcast.active_station_id = radio_id.map(str::to_owned);
        }
        let is_live = current.is_some_and(|entry| {
            compact_bar_controller::live_stream(
                &entry.track_id,
                track.is_some(),
                snapshot.as_deref(),
                state.clock.duration,
            )
        });
        let is_radio = current.is_some_and(|entry| {
            compact_bar_controller::is_radio_stream(&entry.track_id, snapshot.as_deref())
        });
        let waveform_peaks = if is_live {
            Vec::new()
        } else if let Some(entry) = current {
            let occ_key = (Some(entry.entry_id.clone()), entry.track_id.clone());
            let cached_hit = self
                .cached_waveform_peaks
                .as_ref()
                .filter(|(eid, tid, _)| eid == &occ_key.0 && tid == &occ_key.1)
                .map(|(_, _, bars)| bars.clone());
            match cached_hit {
                Some(bars) if !bars.is_empty() => bars,
                Some(_) => {
                    if let Some(raw) = runtime.app().playback().loudnorm_waveform_peaks(&entry.entry_id) {
                        let bars = twilight_core::tae::decode_waveform_peaks_bars(&raw, 120);
                        self.cached_waveform_peaks = Some((occ_key.0, occ_key.1, bars.clone()));
                        bars
                    } else {
                        Vec::new()
                    }
                }
                None => {
                    let raw = snapshot
                        .as_ref()
                        .and_then(|v| {
                            v.get("waveformPeaks")
                                .or_else(|| v.get("replayGain").and_then(|r| r.get("waveformPeaks")))
                                .and_then(|p| p.as_str())
                        })
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            twilight_core::twilight_db::library::get_track_replaygain_json(
                                runtime.app().db(),
                                &entry.track_id,
                            )
                            .ok()
                            .flatten()
                            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
                            .and_then(|v| {
                                v.get("waveformPeaks")
                                    .and_then(|p| p.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            })
                        })
                        .or_else(|| {
                            runtime
                                .app()
                                .playback()
                                .loudnorm_waveform_peaks(&entry.entry_id)
                        });
                    let bars = raw
                        .as_deref()
                        .map(|s| twilight_core::tae::decode_waveform_peaks_bars(s, 120))
                        .unwrap_or_default();
                    self.cached_waveform_peaks = Some((occ_key.0, occ_key.1, bars.clone()));
                    bars
                }
            }
        } else {
            self.cached_waveform_peaks = None;
            Vec::new()
        };
        let stream_title = if is_live {
            state
                .stream_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let format_badge = track.map(|t| t.codec.as_str()).filter(|s| !s.is_empty())
            .or_else(|| snapshot.as_ref()?.get("format")?.as_str())
            .unwrap_or_default().to_ascii_uppercase();
        let sample_rate_hz = track.and_then(|t| t.sample_rate)
            .or_else(|| snapshot.as_ref()?.get("sampleRate")?.as_i64());
        let bit_depth = track.and_then(|t| t.bits_per_sample)
            .or_else(|| snapshot.as_ref()?.get("bitDepth")?.as_i64());
        self.shell.update(cx, |shell, cx| {
            if track_changed && current.is_none() {
                shell.model.queue.open = false;
                shell.model.volume_drawer_open = false;
            }
            if occurrence_changed {
                // Decoder telemetry lags a switch. Seed the badges from the new entry until it arrives.
                let hifi = &mut shell.model.hifi;
                hifi.codec.clone_from(&format_badge);
                hifi.sample_rate_hz = sample_rate_hz.and_then(|n| n.try_into().ok()).unwrap_or_default();
                hifi.bit_depth = bit_depth.and_then(|n| n.try_into().ok()).unwrap_or_default();
            }
            let playback = &mut shell.model.playback;
            playback.is_live = is_live;
            playback.is_radio = is_radio;
            playback.stream_title = stream_title;
            playback.waveform_peaks = waveform_peaks;
            playback.track_id = current.map(|entry| entry.track_id.clone());
            playback.title = track
                .map(|track| track.title.clone())
                .unwrap_or_else(|| text("title"));
            playback.artist = track
                .map(|track| track.artist.clone())
                .unwrap_or_else(|| text("artist"));
            playback.artist_credits=compact_bar_controller::artist_credits(snapshot.as_deref(), &playback.artist);
            playback.album = track
                .map(|track| track.album.clone())
                .unwrap_or_else(|| text("album"));
            playback.cover_url = cover_url;
            if cover_changed {
                shell.model.hifi.cover_color = None;
            }
            shell.model.hifi.sleep_timer = state.sleep_timer.clone();
            let (sleep, use_cover_theme) = runtime.app().settings().hifi_preferences();
            shell.model.hifi.sleep_default_minutes = sleep.default_minutes;
            shell.model.hifi.use_cover_theme = use_cover_theme;
            shell.model.hifi.tools_enabled = true;
            playback.position_sec = display.position;
            playback.duration_sec = if state.clock.duration.is_finite() && state.clock.duration > 0. {
                state.clock.duration
            }
                else { current.map(twilight_core::playback::entry_duration_seconds).unwrap_or(0.) };
            playback.is_playing = display.is_playing;
            playback.is_buffering = display.is_buffering;
            let favorite=runtime.observe_favorite(current);
            playback.is_favorite=favorite.liked;playback.favorite_supported=favorite.available;
            playback.volume = display.volume as f32;
            playback.muted = display.volume <= 0.0001;
            playback.play_mode = play_mode_kind(state.play_mode);
            if let Some(window) = &state.window {
                if shell.model.queue.queue_id != window.queue.id
                    || shell.model.queue.revision != window.queue.revision.max(0) as u64
                    || shell.queue_rows.is_none()
                {
                    shell.queue_rows = Some(queue_source(
                        runtime,
                        window.queue.id.clone(),
                        window.queue.revision,
                    ));
                }
                shell.model.queue.queue_id = window.queue.id.clone();
                shell.model.queue.total = window.queue.total;
                shell.model.queue.current_index = usize::try_from(window.queue.index).ok();
                shell.model.queue.revision = window.queue.revision.max(0) as u64;
                shell.model.queue.selected_entry_id = window.queue.selected_entry_id.clone();
                shell.model.queue.can_undo = window.queue.can_undo;
                shell.model.queue.undo_label = window.queue.undo_label.clone();
            } else {
                shell.model.queue.total = 0;
                shell.model.queue.rows.clear();
                shell.model.queue.queue_id.clear();
                shell.model.queue.current_index = None;
                shell.model.queue.selected_entry_id = None;
                shell.model.queue.can_undo = false;
                shell.model.queue.undo_label = None;
                shell.queue_rows = None;
            }
            cx.notify();
        });
        self.sync_queue_workspace(cx);
        self.refresh_palette(cx);
        let playback = self.shell.read(cx).model.playback.clone();
        // Use the bar's resolved metadata, including snapshot-only queue entries and late artwork.
        let active_track = track_id.as_ref().map(|id| twilight_pages::local_pages::LibraryTrackItem {
            local_artist_links: track.map(|t| t.local_artist_links.clone()).unwrap_or_default(),
            id: id.clone(),
            title: playback.title.clone(),
            artist: playback.artist.clone(),
            album: playback.album.clone(),
            cover_url: playback.cover_url.clone(),
            duration_sec: playback.duration_sec,
            format_badge,
            sample_rate_hz,
            bit_depth,
            ..Default::default()
        });
        let local = &self.local_pages.read(cx).model;
        let id_changed = local.active_track_id != track_id;
        if id_changed || local.active_track != active_track {
            self.local_pages.update(cx, |page, cx| {
                if id_changed {
                    page.catalog_anchor = track_id.as_deref().and_then(|id| {
                        self.library_view.as_ref()?.lock().ok()?.index_of_local_track(id).ok().flatten()
                    });
                    page.model.active_track_id = track_id;
                }
                page.model.active_track = active_track;
                cx.notify();
            });
        }
        self.sync_home_playback(cx);
        let occurrence=current.map(|e|e.entry_id.as_str());
        let technical = if track_changed || self.playing_music.read(cx).instrument_occurrence()!=occurrence {
            let raw=track.and_then(|t| runtime.app().db().read(|c|twilight_core::twilight_db::music_search::track_data(c,t)).ok()).or_else(||snapshot.as_deref().cloned()).unwrap_or_default();
            let t=twilight_pages::playing_music::VisualizerTechnical{
                format:track.map(|t|t.codec.clone()).filter(|s|!s.is_empty()).unwrap_or_else(||raw["format"].as_str().unwrap_or("").into()),
                rate:track.and_then(|t|t.sample_rate).or_else(||raw["sampleRate"].as_i64()).unwrap_or(0).max(0) as u32,
                depth:track.and_then(|t|t.bits_per_sample).or_else(||raw["bitDepth"].as_i64()).unwrap_or(0).max(0) as u32,
                channels:0,
                bitrate:track.and_then(|t|t.bitrate).or_else(||raw["bitrate"].as_i64()).unwrap_or(0).max(0) as u64,
                bytes:raw["size"].as_u64().or_else(||track.and_then(|t|runtime.app().db().read(|c|Ok(c.query_row("SELECT size FROM physical_files WHERE file_key=?1",[&t.file_key],|r|r.get::<_,i64>(0))?)).ok()).map(|x|x.max(0)as u64)).unwrap_or(0),
                source:track.map(|t|t.source.clone()).unwrap_or_else(||raw["source"].as_str().unwrap_or("").into()),
                metadata_bpm:raw["bpmAnalysis"]["bpm"].as_f64().or_else(||raw["bpm"].as_f64()),
            };Some(t)
        }else{None};
        let hifi=&self.shell.read(cx).model.hifi;let lyric_rate=hifi.playback_rate;
        let accent=if hifi.use_cover_theme{hifi.cover_color.unwrap_or(0x1a73e8)}else{0x7c4dff};
        let immersive = self.shell.read(cx).model.window.immersive;
        self.playing_music.update(cx, |page, cx| {
            if let Some(meta)=technical {page.bind_instrument(occurrence,meta);}
            if page.model.is_playing && !playback.is_playing {page.pause_instrument();}
            page.stage.fallback_color=accent;page.stage.playback_rate=lyric_rate;
            let model=&mut page.model;
            model.track_title = playback.title.clone();
            model.track_artist = playback.artist.clone();
            model.track_album = playback.album.clone();
            model.cover_url = playback.cover_url.clone();
            model.quality_badge = track
                .map(|track| track.codec.to_ascii_uppercase())
                .unwrap_or_default();
            model.position_sec = playback.position_sec;
            model.duration_sec = playback.duration_sec;
            model.is_playing = playback.is_playing;
            model.is_favorite = playback.is_favorite;
            model.order_mode = state.play_mode;
            if track_changed {
                model.lines.clear();
            }
            if track_changed {page.lyrics_changed();}
            if immersive {
                cx.notify();
            }
        });
        if self.playing_lyrics.occurrence.as_deref()!=current.map(|e|e.entry_id.as_str()) || track_changed{
            self.sync_live_lyrics(current,cx);
        }
    }

    fn project_playback_clock(
        &mut self,
        runtime: &TwilightRuntime,
        state: &twilight_core::PlaybackCoordinatorState,
        poll_metadata: bool,
        tick_window: Option<&Window>,
        cx: &mut Context<Self>,
    ) {
        let model = &self.shell.read(cx).model;
        let clock = &state.clock;
        let display = self.audio_commands.presentation(state, runtime.app().playback().is_managed_cast());
        if display.volume > 0. {
            self.muted_restore_volume = Some(display.volume);
        }
        let queue = state.window.as_ref().map(|window| &window.queue);
        let entry = state.window.as_ref().and_then(|window| window.current.as_ref());
        let has_duration = clock.duration.is_finite() && clock.duration > 0.;
        let metadata_changed = !model.hifi.tools_enabled
            || model.playback.track_id.as_deref() != entry.map(|entry| entry.track_id.as_str())
            || model.queue.selected_entry_id.as_deref() != entry.map(|entry| entry.entry_id.as_str())
            || queue.is_some_and(|queue| queue.id != model.queue.queue_id
                || queue.revision.max(0) as u64 != model.queue.revision)
            || queue.is_none() && !model.queue.queue_id.is_empty()
            || model.playback.play_mode != play_mode_kind(state.play_mode)
            || model.hifi.sleep_timer != state.sleep_timer
            || model.playback.is_live && model.playback.stream_title.as_deref()
                != state.stream_title.as_deref().map(str::trim).filter(|s| !s.is_empty())
            || self.projected_entry.as_ref() != entry
            || entry.is_some() && self.projected_has_duration != has_duration;
        // Artwork can finish between two successful try_snapshot calls. Only
        // acknowledge its generation once this occurrence has actually seen it.
        let mut artwork_changed = false;
        if !metadata_changed && self.projected_artwork_revision.is_some_and(|r| r != runtime.artwork().revision()) {
            let (cover, revision) = CoverResolver::new(runtime).current_cover(
                entry.and_then(|e| e.track.as_ref()), self.projected_snapshot.as_deref(),
            );
            self.projected_artwork_revision = revision;
            artwork_changed = cover != model.playback.cover_url;
        }
        if metadata_changed || artwork_changed || (poll_metadata && entry.is_some()
            && !model.playback.is_live && self.cached_waveform_peaks.is_none()) {
            self.project_playback(runtime, state, cx);
            if metadata_changed {
                cx.notify();
            }
            return;
        }
        // The metadata projection already parsed the duration for this entry.
        let duration = if has_duration { clock.duration } else { model.playback.duration_sec };
        let immersive = model.window.immersive;
        let position_changed = model.playback.position_sec != display.position;
        let transport_changed = model.playback.duration_sec != duration
            || model.playback.is_playing != display.is_playing;
        let clock_changed = position_changed || transport_changed;
        let controls_changed = transport_changed
            || model.playback.is_buffering != display.is_buffering
            || model.playback.volume != display.volume as f32;
        let rate = model.hifi.playback_rate;
        let rate_changed = self.playing_music.read(cx).stage.playback_rate != rate;
        if position_changed || controls_changed {
            self.shell.update(cx, |shell, cx| {
                let redraw = controls_changed || tick_window.is_none_or(|window| {
                    shell.playback_position_needs_redraw(display.position, window, cx)
                });
                shell.model.playback.position_sec = display.position;
                shell.model.playback.duration_sec = duration;
                shell.model.playback.is_playing = display.is_playing;
                shell.model.playback.is_buffering = display.is_buffering;
                shell.model.playback.volume = display.volume as f32;
                shell.model.playback.muted = display.volume <= 0.0001;
                if redraw {
                    cx.notify();
                }
            });
        }
        if clock_changed || rate_changed {
            self.playing_music.update(cx, |page, cx| {
                page.stage.playback_rate = rate;
                if page.model.is_playing && !display.is_playing { page.pause_instrument(); }
                page.model.position_sec = display.position;
                page.model.duration_sec = duration;
                page.model.is_playing = display.is_playing;
                if immersive {
                    cx.notify();
                }
            });
        }
        if transport_changed {
            self.sync_home_playback(cx);
        }
        if controls_changed {
            self.refresh_palette(cx);
        }
        if poll_metadata {
            self.poll_playback_extras(runtime, entry, cx);
        }
    }

    fn poll_playback_extras(
        &mut self,
        runtime: &TwilightRuntime,
        entry: Option<&twilight_core::twilight_db::queue::QueueEntryView>,
        cx: &mut Context<Self>,
    ) {
        let favorite = runtime.observe_favorite(entry);
        let (sleep, use_cover_theme) = runtime.app().settings().hifi_preferences();
        let m = &self.shell.read(cx).model;
        let favorite_changed = m.playback.is_favorite != favorite.liked
            || m.playback.favorite_supported != favorite.available;
        let theme_changed = m.hifi.use_cover_theme != use_cover_theme;
        let peaks = entry.filter(|_| !m.playback.is_live && m.playback.waveform_peaks.is_empty())
            .and_then(|e| runtime.app().playback().loudnorm_waveform_peaks(&e.entry_id))
            .map(|raw| twilight_core::tae::decode_waveform_peaks_bars(&raw, 120))
            .filter(|peaks| !peaks.is_empty());
        if !favorite_changed && !theme_changed && peaks.is_none()
            && m.hifi.sleep_default_minutes == sleep.default_minutes {
            return;
        }
        let immersive = m.window.immersive;
        let accent = if use_cover_theme { m.hifi.cover_color.unwrap_or(0x1a73e8) } else { 0x7c4dff };
        if let (Some(entry), Some(peaks)) = (entry, peaks.as_ref()) {
            self.cached_waveform_peaks = Some((Some(entry.entry_id.clone()), entry.track_id.clone(), peaks.clone()));
        }
        self.shell.update(cx, |shell, cx| {
            let m = &mut shell.model;
            m.playback.is_favorite = favorite.liked;
            m.playback.favorite_supported = favorite.available;
            m.hifi.sleep_default_minutes = sleep.default_minutes;
            m.hifi.use_cover_theme = use_cover_theme;
            if let Some(peaks) = peaks { m.playback.waveform_peaks = peaks; }
            cx.notify();
        });
        if favorite_changed || theme_changed {
            self.playing_music.update(cx, |page, cx| {
                page.model.is_favorite = favorite.liked;
                page.stage.fallback_color = accent;
                if immersive { cx.notify(); }
            });
        }
    }

    fn handle_dialog_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        match action {
            DialogsAction::FileTags(action) => self.handle_file_tags(action, cx),
            DialogsAction::DismissModal if self.dialogs_host.read(cx).model.file_tags.is_some() => {
                self.handle_file_tags(twilight_pages::dialogs::file_tags::Action::Close, cx)
            }
            a @ (DialogsAction::Versions(_)
            | DialogsAction::AlbumRating(_)
            | DialogsAction::RetryPlaylistMigration
            | DialogsAction::ResolvePlaylistMigration { .. }
            | DialogsAction::RestorePlaylistMigration(_)
            | DialogsAction::M1Analytics(_)
            | DialogsAction::M1Curation(_)
            | DialogsAction::M1Maintenance(_)
            | DialogsAction::M1MusicMetadataSetupChoose(_)) => {
                self.handle_local_dialog_action(a, cx)
            }
            a @ (DialogsAction::WorkspaceName(_)
            | DialogsAction::WorkspaceSelect(_)
            | DialogsAction::WorkspaceDeleteReview(_)
            | DialogsAction::WorkspaceCancelRestore
            | DialogsAction::WorkspaceSave(_)
            | DialogsAction::WorkspaceRename
            | DialogsAction::WorkspaceDelete
            | DialogsAction::WorkspaceRestore(_)
            | DialogsAction::WorkspaceReload
            | DialogsAction::QueueUndo { .. }
            | DialogsAction::QueueHistoryTab(_)
            | DialogsAction::ToggleNavigationPage(_)
            | DialogsAction::MoveNavigationPage { .. }
            | DialogsAction::StepNavigationPage { .. }
            | DialogsAction::ResetNavigationPages
            | DialogsAction::SetCommandQuery(_)
            | DialogsAction::CommandCompositionStarted
            | DialogsAction::CommandCompositionUpdated(_)
            | DialogsAction::CommandCompositionEnded(_)
            | DialogsAction::CommandHover(_)
            | DialogsAction::CommandKey(_)
            | DialogsAction::CommandPage(_)
            | DialogsAction::CommandRetry
            | DialogsAction::ExecuteCommand(_)) => self.handle_window_dialog_action(a, cx),
            DialogsAction::ConfirmModal(kind) => match kind {
                DialogKind::NavigationPages => self.confirm_window_modal(kind, cx),
                DialogKind::QueueSavePlaylist => self.confirm_queue_save_playlist_modal(cx),
                DialogKind::ZoneCreate => self.confirm_zones_modal(cx),
                DialogKind::LoginDisclaimer => self.confirm_login_disclaimer_modal(cx),
                DialogKind::WorkshopDelete => self.confirm_workshop_delete_modal(cx),
                DialogKind::ZoneConnect
                | DialogKind::ZoneHandoff
                | DialogKind::ZoneRemove
                | DialogKind::SyncGroupComposer
                | DialogKind::SyncGroupDissolve => self.confirm_m13_zone_modal(kind, cx),
                DialogKind::Import
                | DialogKind::PlaylistAction
                | DialogKind::CreateAggregatePlaylist
                | DialogKind::ListeningStatsClear
                | DialogKind::TrackInfo
                | DialogKind::LibraryInbox
                | DialogKind::LibraryLoudness => self.confirm_local_modal(kind, cx),
                _ => self
                    .dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None),
            },
            DialogsAction::QueueAddToPlaylist(act) => self.handle_queue_add_to_playlist(act, cx),
            DialogsAction::NcmPlaylist(act) => self.handle_ncm_playlist(act, cx),
            DialogsAction::ZoneModal(act) => self.handle_zone_modal_action(act, cx),
            DialogsAction::CloseExperienceFlyout => self.close_experience_flyout(cx),
            DialogsAction::ExperienceFlyoutDispatch {
                plugin_id,
                experience_id,
                action_id,
                bind_key,
                value_json,
            } => self.dispatch_experience_flyout_action(
                plugin_id,
                experience_id,
                action_id,
                bind_key,
                value_json,
                cx,
            ),
            DialogsAction::RefreshExperienceFlyout => self.refresh_experience_flyout_command(cx),
            DialogsAction::SetPlaylistMoveTarget(value) => {
                self.dialogs_host.update(cx,|host,cx|{host.model.playlist_move_target=value;cx.notify();});
            }
            DialogsAction::SetInputText { dialog, value } => {
                self.dialogs_host.update(cx, |host, _| match dialog {
                    DialogKind::QueueSavePlaylist
                    | DialogKind::PlaylistAction
                    | DialogKind::CreateAggregatePlaylist => host.model.playlist_name_input = value,
                    DialogKind::AlbumMetadata => host.model.album_edit_title = value,
                    DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::SyncGroupComposer => host.model.selected_zone_name = value,
                    _ => {}
                });
            }
            DialogsAction::DismissModal => {
                if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::QueueAddToPlaylist)
                    && !self.dismiss_queue_playlist(cx) {return}
                if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::Import) && self.dialogs_host.read(cx).model.import_dialog.choosing_folder{return}

                if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::ExternalPlaylistImport){self.close_importer(cx);return}
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::MusicVersions)
                {
                    if self.close_embedded_versions(cx){return;}
                    if self.versions.saving() {
                        return;
                    }
                    let back = self.versions.returns_to_release()
                        && self.dialogs_host.read(cx).model.album_rating.is_some();
                    self.versions.clear();
                    if back {
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.active_dialog = Some(DialogKind::AlbumMetadata);
                            cx.notify()
                        });
                        return;
                    }
                }
                if self.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::TrackInfo) {
                    self.recording_personal.tags.clear(); self.recording_personal.scope=None;
                    self.dialogs_host.update(cx,|host,_|host.track_exploration=None);
                }
                self.dismiss_rating_details(cx);
                if self.dialogs_host.read(cx).model.active_dialog
                    == Some(DialogKind::CommandPalette)
                {
                    self.palette_request += 1;
                    if let Some(cancel) = self.palette_cancel.take() {
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                }

                if let Some(cancel) = self.workspace_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.workspace_request += 1;
                self.dialogs_host.update(cx, |host, _| {
                    host.model.queue_workspace.pending = false;
                    host.model.queue_workspace.restoring = false;
                });
                if self.dialogs_host.read(cx).model.navigation_editor.pending
                    || self.dialogs_host.read(cx).model.playlist_migration.pending
                {
                    return;
                }
                self.dismiss_album_dialog(cx);
                self.dismiss_manual_create();
                self.playlist_edit_target = None;
                if let Some(cancel) = self.playlist_create_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                if let Some(cancel) = self.ncm_playlist_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.ncm_playlist_draft = None;
                self.playlist_create_request += 1;
                self.dialogs_host.update(cx, |host, _| {
                    host.model.playlist_save_pending = false;
                    host.model.queue_save_pending = false;
                    host.model.queue_save_error.clear();
                });
                self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
                self.playlist_create_tracks.clear();
                self.local_domain.reset_curation_modal_guards();
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.import_dialog.pending_commands.clear();
                    dh.model.track_info.pending_commands.clear();
                    dh.model.track_info.saving = false;
                    dh.model.active_dialog = None;
                });
            }
            DialogsAction::SetOnboardingStep(step) => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.onboarding_step = step);
            }
            DialogsAction::ToggleTaskCenter => self.toggle_task_archive(cx),
            DialogsAction::MetadataConsent(enabled) => self.choose_metadata_consent(enabled, cx),
            DialogsAction::Archive(g, a) => self.archive_intent(g, a, cx),
            DialogsAction::ToggleDoNotDisturb => self.archive_dnd(cx),
            DialogsAction::ClearNotifications => {
                self.dialogs_host.update(cx, |dh, _| dh.model.tasks.clear());
            }
            _ => {}
        }
    }

    fn cast_gesture(&self,cmd:twilight_core::hub::CastTransportCommand)->bool{
        let Some(rt)=self.runtime.as_ref()else{return false};let events=self.event_queue.clone();
        rt.submit_managed_cast(cmd,move|result|push_event(&events,AppEvent::ReceiverTransportChanged(result.map_err(|e|e.to_string()))))
    }

    fn submit_audio_command(&mut self, command: AudioCommand, cx: &mut Context<Self>) {
        if self.audio_presentation_suspended {
            return;
        }
        let Some(runtime) = self.runtime.clone() else { return };
        let Some(context) = cx.try_global::<SessionContext>() else { return };
        let shell = &self.shell.read(cx).model;
        let restore = self.muted_restore_volume.unwrap_or(twilight_core::DEFAULT_SOFTWARE_VOLUME);
        let pending = self.audio_commands.submit(
            &self.audio_lane,
            runtime,
            self.event_queue.clone(),
            context.audio_command_errors(),
            cx,
            command,
            audio_commands::Displayed {
                occurrence: shell.queue.selected_entry_id.clone(),
                playing: shell.playback.is_playing,
                volume: f64::from(shell.playback.volume),
                restore_volume: restore,
            },
        );
        match pending {
            Some(audio_commands::Intent::Playing(playing)) => self.project_playing_intent(playing, cx),
            Some(audio_commands::Intent::Position(position)) => self.project_seek_intent(position, cx),
            Some(audio_commands::Intent::Volume(volume)) => self.project_volume_intent(volume, cx),
            None => {}
        }
    }

    pub(crate) fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        if self.cast_gesture(twilight_core::hub::CastTransportCommand::Toggle){return}
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::TogglePlay, cx);
            return;
        }
        let next = !self.shell.read(cx).model.playback.is_playing;
        self.set_playing(next, cx);
    }

    pub(crate) fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        use twilight_core::hub::CastTransportCommand as Cast;if self.cast_gesture(if playing{Cast::Play}else{Cast::Pause}){return}
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::SetPlaying(playing), cx);
            return;
        } else if !self.is_tour_mode {
            self.report_error("播放服务尚未就绪".into(), cx);
            return;
        }
        self.project_playing_intent(playing, cx);
        self.sync_secondary_windows(cx);
    }

    fn project_playing_intent(&mut self, playing: bool, cx: &mut Context<Self>) {
        let immersive = self.shell.read(cx).model.window.immersive;
        self.shell.update(cx, |shell, cx| {
            shell.model.playback.is_playing = playing;
            shell.model.playback.is_buffering = false;
            cx.notify();
        });
        self.sync_home_playback(cx);
        self.playing_music.update(cx, |page, cx| {
            if page.model.is_playing && !playing {
                page.pause_instrument();
            }
            page.model.is_playing = playing;
            if immersive {
                cx.notify();
            }
        });
    }

    pub(crate) fn step_track(&mut self, delta: isize, cx: &mut Context<Self>) {
        use twilight_core::hub::CastTransportCommand as Cast;if self.cast_gesture(if delta>0{Cast::Next(true)}else{Cast::Previous(true)}){return}
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::Step { next: delta > 0 }, cx);
            return;
        }
        let len = self.shell.read(cx).model.queue.rows.len();
        if len == 0 {
            return;
        }
        let next = ((self.active_track_index as isize + delta).rem_euclid(len as isize)) as usize;
        self.activate_track_index(next, cx);
    }

    pub(crate) fn activate_track_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        let shell = &self.shell.read(cx).model;
        let Some(row) = shell.queue.rows.get(idx) else {
            return;
        };
        self.active_track_index = idx;
        if self.runtime.is_some() {
            let mode = match shell.playback.play_mode {
                PlayModeKind::Sequential => PlaybackOrderMode::Sequential,
                PlayModeKind::ListLoop => PlaybackOrderMode::ListLoop,
                PlayModeKind::RepeatOne => PlaybackOrderMode::Repeat,
                PlayModeKind::Shuffle => PlaybackOrderMode::Shuffle,
                PlayModeKind::Heart => PlaybackOrderMode::Heart,
            };
            let items = shell.queue.rows.iter().map(|row| QueueInsertItem {
                track_id: row.track_id.clone(),
                snapshot_json: None,
            }).collect();
            self.submit_audio_command(AudioCommand::LoadTracks { items, index: idx, mode }, cx);
            return;
        }
        let row = row.clone();
        // Disconnected screenshot tour: no files or database are read.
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
            pm.update_model(m, true);
        });
        self.sync_secondary_windows(cx);
    }

    pub(crate) fn seek_ratio(&mut self, ratio: f64, cx: &mut Context<Self>) {
        let playback = &self.shell.read(cx).model.playback;
        if !ratio.is_finite() || playback.is_live || !playback.duration_sec.is_finite() || playback.duration_sec <= 0. { return; }
        let dur = playback.duration_sec;
        self.seek_seconds(ratio.clamp(0.0, 1.0) * dur, cx);
    }

    /// The standalone mini accepts absolute seeks independently of the main LIVE rail.
    pub(super) fn seek_seconds(&mut self, value: f64, cx: &mut Context<Self>) {
        if !value.is_finite() { return; }
        let duration = self.shell.read(cx).model.playback.duration_sec;
        let pos = if duration.is_finite() && duration > 0. {
            value.clamp(0., duration)
        } else {
            value.max(0.)
        };
        if self.cast_gesture(twilight_core::hub::CastTransportCommand::Seek(pos)){return}
        if self.runtime.is_some() {
            let occurrence = self.shell.read(cx).model.queue.selected_entry_id.clone();
            if let Some(occurrence) = occurrence {
                self.submit_audio_command(AudioCommand::Seek { occurrence, position: pos }, cx);
            }
            return;
        }
        self.project_seek_intent(pos, cx);
        self.sync_secondary_windows(cx);
    }

    fn project_seek_intent(&mut self, position: f64, cx: &mut Context<Self>) {
        let immersive = self.shell.read(cx).model.window.immersive;
        self.shell.update(cx, |shell, cx| {
            shell.model.playback.position_sec = position;
            cx.notify();
        });
        self.sync_home_playback(cx);
        self.playing_music.update(cx, |page, cx| {
            page.preview_seek(position);
            if immersive {
                cx.notify();
            }
        });
    }

    pub(crate) fn set_volume(&mut self, vol: f64, cx: &mut Context<Self>) {
        let requested = if vol.is_nan() { 0. } else { vol.clamp(0.0, 1.0) };
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::SetVolume(requested), cx);
        } else {
            self.project_volume_intent(requested, cx);
            self.sync_secondary_windows(cx);
        }
    }

    pub(crate) fn toggle_user_mute(&mut self, cx: &mut Context<Self>) {
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::ToggleMute, cx);
        } else {
            let restore = self.muted_restore_volume.unwrap_or(twilight_core::DEFAULT_SOFTWARE_VOLUME).max(0.01);
            let volume = if self.shell.read(cx).model.playback.volume > 0. { 0. } else { restore };
            self.project_volume_intent(volume, cx);
            self.sync_secondary_windows(cx);
        }
    }

    fn project_volume_intent(&mut self, v: f64, cx: &mut Context<Self>) {
        if v > 0. { self.muted_restore_volume = Some(v); }
        self.shell.update(cx, |sh, cx| {
            sh.model.playback.volume = v as f32;
            sh.model.playback.muted = v <= 0.0001;
            cx.notify();
        });
    }

    pub(crate) fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let liked = if let Some(runtime) = &self.runtime {
            let Some(id)=self.playing_lyrics.occurrence.clone() else{return};
            let (rt,queue)=(runtime.clone(),self.event_queue.clone());
            gpui_tokio::Tokio::spawn(cx,async move{
                if let Err(e)=rt.toggle_playing_favorite(id).await{push_event(&queue,AppEvent::RuntimeError(e.to_string()));}
            }).detach();
            return;
        } else if self.is_tour_mode {
            !self.shell.read(cx).model.playback.is_favorite
        } else {
            return;
        };
        self.shell
            .update(cx, |sh, _| sh.model.playback.is_favorite = liked);
        self.playing_music.update(cx, |pm, _| {
            let mut m = pm.model.clone();
            m.is_favorite = liked;
            pm.update_model(m, false);
        });
        self.sync_secondary_windows(cx);
    }

    pub(crate) fn cycle_play_mode(&mut self, cx: &mut Context<Self>) {
        if self.runtime.is_some() {
            self.submit_audio_command(AudioCommand::CyclePlayMode, cx);
            return;
        }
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

    pub(crate) fn suspend_audio_presentation(&mut self) -> Vec<tokio::task::JoinHandle<()>> {
        self.audio_presentation_suspended = true;
        self.spectrum_lease_active = false;
        self.audio_lane.discard_window_work();
        self.audio_commands.stop();
        if let Some(queue_id) = self.audio_commands.take_queue_edit() {
            push_event(&self.event_queue, AppEvent::QueueRowEdited { queue_id, result: Ok(()) });
        }
        self.audio_presentation.take().map(|audio| audio.stop())
            .into_iter().chain(self.dsp_domain.stop_polling()).collect()
    }

    pub(crate) fn resume_audio_presentation(&mut self) {
        self.audio_presentation_suspended = false;
    }

    fn refresh_artwork(&mut self, rt: &TwilightRuntime, window: &Window, cx: &mut Context<Self>) {
        self.sync_account_badge(cx);
        // The home charts store resolved URIs. Keep those up to date even when
        // unmounted; other views look up their images when they next render.
        let local_mounted = window.was_view_rendered(self.local_pages.entity_id());
        self.local_pages.update(cx, |page, cx| {
            let charts = crate::library_projection::refresh_ncm_toplist_covers(rt, &mut page.model.ncm_toplists);
            if local_mounted && (page.awaiting_artwork() || (charts && page.model.route == LocalPageRoute::Home)) {
                cx.notify();
            }
        });
        for view in [self.provider_library.entity_id(), self.provider_accounts.entity_id(), self.cloud_library.entity_id()] {
            if window.was_view_rendered(view) {
                gpui::App::notify(cx, view);
            }
        }
        if window.was_view_rendered(self.discovery_pages.entity_id()) {
            self.discovery_pages.update(cx, |v, cx| v.artwork_changed(cx));
        }
        if window.was_view_rendered(self.artist_profile.entity_id()) {
            self.artist_profile.update(cx, |v, cx| v.artwork_changed(cx));
        }
        // Search results and queue rows render directly inside the shell.
        let model = &self.shell.read(cx).model;
        if (model.queue.open || model.active_page_id == "search"
            || model.playback.cover_url.as_deref().is_some_and(|s| s.starts_with("twilight-media://image/native-")))
            && window.was_view_rendered(self.shell.entity_id())
        {
            gpui::App::notify(cx, self.shell.entity_id());
        }
    }

    fn tick_live_state(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.tick_local_domain();
        self.tick_window_domain();
        if !self.audio_presentation_suspended {
            self.tick_dsp_domain(_window, cx);
        }
        self.tick_settings_domain(cx);
        self.tick_appearance_domain(cx);
        self.tick_plugins_domain(cx);
        self.tick_native_rhine(_window,cx);
        if let Some(v)=&self.sdk_collection {v.update(cx,|v,cx|v.poll(cx));}
        self.tick_shell_notices(cx);
        wallpaper_movie::webview_experience::tick(self,_window,cx);
        self.tick_wallpaper_movie(cx);
        if !self.is_tour_mode && let Some(rt)=self.runtime.as_ref() && (self.dynamic_island_win.is_some() || rt.experience_host().overlay_visible()) && cx.try_global::<SessionContext>().is_some() {
            let eq=self.event_queue.clone();
            let cb=DynamicIslandCallbacks{on_command:Some(Arc::new(move|cmd|push_event(&eq,AppEvent::MiniCommand(cmd)))),..Default::default()};
            if let Err(err)=crate::plugin_island::reconcile_with_lyrics(&mut self.dynamic_island_win,rt,self.main_display,cb,true,Some(&self.seed_bundle.dynamic_island_lyrics),cx){tracing::warn!(%err,"plugin overlay window");}
        }
        self.expire_displayed_metadata(cx);
        self.poll_home_signal(cx);
        if !self.is_tour_mode {
            self.poll_zones(cx);
        }
        let now = Instant::now();
        self.last_tick = now;
        let telemetry_due = now.duration_since(self.last_telemetry_poll) >= Duration::from_millis(500);
        if telemetry_due {
            self.last_telemetry_poll = now;
            // Only mounted shared panels rely on the polling cadence. The
            // ordinary library and player have their own change notifications.
            let m = &self.shell.read(cx).model;
            if m.active_tool.is_some() || m.hifi.open || m.hifi.sleep_timer.is_some()
                || matches!(m.active_page_id.as_str(), "radio" | "network" | "plugins" | "zones")
                || self.dialogs_host.read(cx).model.active_dialog.is_some()
            {
                cx.notify();
            }
        }
        if let Ok(mut shared) = self.shared.lock() {
            let ready = crate::desktop_session::ready(cx);
            if shared.settings_workspace.window_lifecycle.ready != ready {
                shared.settings_workspace.window_lifecycle.ready = ready;
                cx.notify();
            }
        }

        if self.is_tour_mode {
            // Keep companion spring animations crisp without mutating tour playback position.
            let now_ms = now_epoch_ms().max(0) as u64;
            if let Some(handle) = &self.mini_player_win {
                let _ = handle.update(cx, |w, _, cx| {
                    if w.step_animations(now, now_ms) {
                        cx.notify();
                    }
                });
            }
            if let Some(handle) = &self.dynamic_island_win {
                let _ = handle.update(cx, |w, _, cx| {
                    if w.tick(now, now_ms) {
                        cx.notify();
                    }
                });
            }
            return;
        }

        // Poll native audio playback & visualization tap when `TwilightRuntime` is live.
        if let Some(rt) = self.runtime.clone() {
            let h=&self.shell.read(cx).model.hifi;
            let show=h.open && h.active_tab==twilight_shell::view_model::HifiPanelTab::Output;
            if self.output_extras_open!=show{self.output_extras_open=show;self.output_extras.update(cx,|e,cx|if show{e.enter(cx)}else{e.leave(cx)});}
            if !self.output_extras_watching && rt.app().playback().native().is_some(){self.output_extras_watching=true;self.output_extras.update(cx,|e,cx|e.watch(cx));}
            if let Ok(s)=self.shared.lock() {
                let visible=s.active_tool==Some(TitleBarTool::Settings)&&s.settings_workspace.active_section==SettingsSectionKey::Playback;
                if self.settings_audio_visible!=visible{
                    self.settings_audio_visible=visible;
                    let panels=s.settings_audio_panels.clone();drop(s);
                    if let Some(panels)=panels{for v in panels{v.update(cx,|p,cx|if visible{p.enter(cx)}else{p.leave(cx)});}}
                }
            }
            self.provider_accounts.update(cx,|a,cx|a.probe_title(cx));
            let art = rt.artwork().revision();
            if art != self.last_artwork_revision {
                self.last_artwork_revision = art;
                self.refresh_artwork(&rt, _window, cx);
            }
            let initial_catalog = self.catalog_updates.is_none();
            let catalog = self
                .catalog_updates
                .get_or_insert_with(|| rt.app().subscribe_catalog_index());
            if initial_catalog || catalog.has_changed().unwrap_or(false) {
                let status = catalog.borrow_and_update().clone();
                if !matches!(
                    status,
                    twilight_core::catalog_index::CatalogIndexStatus::Indexing
                ) {
                    self.refresh_clean_rating(self.rating_generation(), cx);
                }
            }
            let initial = self.scan_updates.is_none();
            let updates = self
                .scan_updates
                .get_or_insert_with(|| rt.app().scan_service().subscribe());
            if initial || updates.has_changed().unwrap_or(false) {
                let snapshot = updates.borrow_and_update().clone();
                if let Ok(mut state) = self.shared.lock() {
                    project_scan(&snapshot, &mut state.settings_workspace);
                }
                cx.notify();
                if snapshot.job_id > 0 && !snapshot.state.is_active() {
                    self.refresh_library(cx);
                }
            }
            self.project_podcast_progress(&rt);
            let playback = rt.app().playback().try_shared_snapshot();
            if let Some(st) = &playback {
                self.project_playback_clock(&rt, st, telemetry_due, Some(_window), cx);
                let page=self.playing_music.read(cx);let active=self.shell.read(cx).model.window.immersive&&!page.model.visualizer_open;
                if active || self.movie.has_surface_work() || self.shell.read(cx).model.window.mv_cinema_active {
                let projection=self.movie.sync(&rt,st,active,page.stage.mv_dark_text,cx);
                let cinema=projection.surface.is_some()&&projection.mode==twilight_gpu_fx::MvDisplayMode::Cinema;
                let pos=_window.mouse_position();let (x,y)=(f32::from(pos.x),f32::from(pos.y));
                let view=_window.viewport_size();let h=f32::from(view.height);let w=f32::from(view.width);
                let hover=_window.is_window_hovered();
                let shell=&self.shell.read(cx).model;
                let pb=twilight_shell::player_bar::resolve_player_bar_geometry(shell).bounds;
                let bar=x>=pb.x&&x<=pb.x+pb.width&&y>=pb.y&&y<=pb.y+pb.height;
                let on_controls=shell.window.mv_cinema_revealed && hover && (y<=40.||bar||(y<103.&&(x<175.||x>w-100.)));
                let hold=on_controls||self.playing_music.read(cx).holds_movie_chrome()||shell.volume_drawer_open||shell.queue.open||shell.hifi.open;
                let shown=self.cinema.tick(cinema,hover.then_some((x,y)),h,hold,Instant::now());
                let chrome_changed = shell.window.mv_cinema_active != cinema || shell.window.mv_cinema_revealed != shown;
                if chrome_changed {
                    self.shell.update(cx, |s, cx| {
                        s.model.window.mv_cinema_active = cinema;
                        s.model.window.mv_cinema_revealed = shown;
                        cx.notify();
                    });
                    cx.notify();
                }
                self.playing_music.update(cx,|page,cx|{
                    if !cinema{page.reset_movie_hover();}
                    page.movie_animating=projection.advancing;page.model.mv_chrome_revealed=shown;
                    page.model.movie=projection.controls;page.model.mv_mode=projection.mode;page.model.mv_original_audio=projection.wanted;
                    page.model.mv_enabled=projection.surface.is_some();page.mv_surface=projection.surface;
                    cx.notify();
                });
                if let Some(note)=projection.notice{self.report_error(note,cx);}
                }
            }
            // A busy transport can miss one snapshot. Keep the last projected state in that case.
            let geometry=twilight_shell::player_bar::resolve_player_bar_geometry(&self.shell.read(cx).model);
            let reserve=if geometry.presentation.hidden || (geometry.presentation.auto_hide && !self.shell.read(cx).model.auto_hide_revealed){0.}else{geometry.bounds.height};
            self.playing_music.update(cx,|p,_|p.set_bar_reserve(reserve));
            let playing_stage=self.playing_music.read(cx);
            let stage_visible=self.shell.read(cx).model.window.immersive;
            let stage_visualizer=stage_visible && playing_stage.model.visualizer_open;
            let stage_reacts=stage_visible && !stage_visualizer && playing_stage.stage.backdrop==twilight_core::NowPlayingBackground::Fluid && playing_stage.stage.full_motion && playing_stage.stage.fluid.audio_reactive && playing_stage.model.is_playing;
            let analyzer_running=stage_visualizer && playing_stage.instrument_visible() && playing_stage.model.is_playing;
            let compact_visible = _window.is_visible() && reserve > 0. && geometry.visualizer_stage_height_px > 0.;
            let playing = playback.as_ref().map_or(playing_stage.model.is_playing, |state| {
                state.clock.state == PlaybackTransportState::Playing
            });
            let spectrum_mode = audio_presentation::SpectrumMode::for_demand(
                playing,
                analyzer_running && _window.is_visible(),
                self.dynamic_island_win.is_some(),
                (stage_reacts && _window.is_visible()) || compact_visible,
            );
            if stage_visualizer && !analyzer_running && self.playing_music.read(cx).instrument_active() {
                self.playing_music.update(cx,|p,cx|{p.pause_instrument();cx.notify()});
            }
            let hifi_open = self.shell.read(cx).model.hifi.open && _window.is_visible();
            if !hifi_open {
                self.last_output_stage_poll = None;
                self.observed_output_stage = None;
            }
            let poll_stage = hifi_open && self.last_output_stage_poll
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(500));
            let casting = rt.app().playback().is_managed_cast();
            if !casting {
                self.cast_playback_info = None;
                self.last_cast_info_poll = None;
            }
            let poll_cast = casting && self.last_cast_info_poll
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(500));
            let sampling = spectrum_mode != audio_presentation::SpectrumMode::Off;
            if !sampling && std::mem::take(&mut self.spectrum_presented) {
                self.island_spectrum_analyzer = None;
                self.last_island_spectrum_at = None;
                self.island_wave_energies = [0.; 6];
                if self.playing_music.read(cx).stage.energy != 0. {
                    self.playing_music.update(cx, |page, cx| {
                        page.stage.energy = 0.;
                        cx.notify();
                    });
                }
                self.shell.update(cx, |shell, cx| {
                    let playback = &mut shell.model.playback;
                    playback.spectrum.clear();
                    playback.waveform.clear();
                    if compact_visible {
                        cx.notify();
                    }
                });
            }
            let demand = audio_presentation::Demand {
                spectrum: spectrum_mode,
                occurrence: if sampling { self.shell.read(cx).model.queue.selected_entry_id.clone() } else { None },
                clock_epoch: playback.as_ref().map(|state| state.clock.epoch),
            };
            let sample = self.audio_presentation.as_mut().and_then(|audio| audio.take_sample());
            let mut spectrum = None;
            if let Some(sample) = sample {
                self.spectrum_lease_active = sample.lease_active;
                if hifi_open && sample.polled_output_stage {
                    self.observed_output_stage = sample.output_stage;
                }
                if casting && sample.polled_cast {
                    self.cast_playback_info = sample.cast_playback_info;
                }
                if playback.is_some() && sample.demand == demand {
                    spectrum = sample.spectrum;
                }
            }
            if !self.audio_presentation_suspended
                && ((sampling && playback.is_some()) || (!sampling && self.spectrum_lease_active)
                    || poll_stage || poll_cast)
            {
                let audio = self.audio_presentation.get_or_insert_with(|| {
                    audio_presentation::AudioPresentation::new(rt.clone(), cx)
                });
                if audio.request(demand, poll_stage, poll_cast) {
                    if poll_stage {
                        self.last_output_stage_poll = Some(now);
                    }
                    if poll_cast {
                        self.last_cast_info_poll = Some(now);
                    }
                }
            }
            if let Some(vis) = spectrum {
                self.spectrum_presented = true;
                let full_spectrum: Vec<f32> = vis.spectrum.iter().map(|&v| v as f32).collect();
                let spec: Vec<f32> = if full_spectrum.len() > 256 {
                    (0..256)
                        .map(|i| full_spectrum[i * full_spectrum.len() / 256])
                        .collect()
                } else {
                    full_spectrum.iter().take(256).copied().collect()
                };
                let wave: Vec<f32> = vis.waveform.iter().take(256).map(|&v| v as f32).collect();
                if spectrum_mode == audio_presentation::SpectrumMode::Island {
                    if vis.sample_rate > 0
                        && self
                            .island_spectrum_analyzer
                            .as_ref()
                            .is_none_or(|analyzer| {
                                (analyzer.sample_rate() - vis.sample_rate as f64).abs() > 0.5
                            })
                    {
                        self.island_spectrum_analyzer =
                            Some(twilight_windows::apple_wave::SpectrumAnalyzer::new(
                                6,
                                vis.sample_rate as f64,
                            ));
                        self.last_island_spectrum_at = None;
                    }
                    if let Some(analyzer) = self.island_spectrum_analyzer.as_mut() {
                        if vis.oscilloscope.len() >= 2048 {
                            let pcm: Vec<f32> =
                                vis.oscilloscope.iter().map(|&v| v as f32).collect();
                            analyzer.push_samples(&pcm);
                        }
                        let dt = self
                            .last_island_spectrum_at
                            .map(|last| now.duration_since(last).as_secs_f64())
                            .unwrap_or(1.0 / 60.0)
                            .clamp(0.001, 0.2);
                        self.last_island_spectrum_at = Some(now);
                        let energies = analyzer.step(dt);
                        for (index, energy) in self.island_wave_energies.iter_mut().enumerate() {
                            *energy = energies.get(index).copied().unwrap_or(0.0) as f32;
                        }
                    }
                } else if spectrum_mode == audio_presentation::SpectrumMode::Analyzer
                    && !vis.visualizer_bars.is_empty()
                {
                    let analyzer_bars: Vec<f32> =
                        vis.visualizer_bars.iter().map(|&v| v as f32).collect();
                    self.island_wave_energies =
                        twilight_windows::apple_wave::band_energies_from_visualizer_bars(
                            &analyzer_bars,
                            vis.sample_rate,
                        );
                }
                if stage_reacts || stage_visualizer{
                    self.playing_music.update(cx,|p,cx|{
                        p.stage.energy=if stage_reacts{twilight_gpu_fx::extract_low_frequency_energy(&spec,vis.sample_rate)}else{0.};
                        if stage_visualizer{
                            if analyzer_running && vis.active && vis.tap_status!="synthetic-fallback" {
                                p.instrument_signal(vis.sample_rate,&vis.visualizer_bars,&vis.waveform,vis.peak_db,vis.rms_db,vis.lufs_momentary);
                            } else {p.stop_instrument();}
                        }
                        cx.notify();
                    });
                }
                self.shell.update(cx, |sh, cx| {
                    if sh.model.playback.spectrum != spec || sh.model.playback.waveform != wave {
                        sh.model.playback.spectrum = spec;
                        sh.model.playback.waveform = wave;
                        if compact_visible {
                            cx.notify();
                        }
                    }
                });
            }
            if telemetry_due {
                let loudness_progress = {
                    let m = &self.local_pages.read(cx).model.maintenance;
                    m.loudness_running
                        .then_some((m.loudness_completed, m.loudness_total))
                };
                if loudness_progress != self.last_loudness_progress {
                    self.last_loudness_progress = loudness_progress;
                    self.cached_waveform_peaks = None;
                    crate::desktop_session::request(
                        cx,
                        SessionCommand::SetLoudnessProgress(loudness_progress),
                    );
                }
                self.sync_dsp_deck(cx);
                self.observe_release_tags(cx);
                self.observe_release_panel(cx);
                self.observe_task_archive(cx);
                self.observe_metadata_consent(cx);
                self.observe_wizard(cx);
                self.observe_album_preview(cx);
                let settings = rt.app().settings().shared_snapshot();
                let settings_open = self.shell.read(cx).model.active_tool == Some(TitleBarTool::Settings);
                if settings_open || self.projected_settings.as_ref().is_none_or(|s| !Arc::ptr_eq(s, &settings)) {
                    self.refresh_settings_projection();
                    self.projected_settings = Some(settings);
                }
                let occurrence = playback.as_ref()
                    .and_then(|s| s.window.as_ref()?.current.as_ref())
                    .map(|e| e.entry_id.as_str());
                let observed = rt.app().playback().observed_native_playback_info(occurrence);
                let info = if casting { self.cast_playback_info.as_ref() } else { observed.as_deref() };
                if playback.is_some()
                    && !rt.app().playback().audio_recovery_state().busy()
                    && let Some(info) = info
                {
                    let out = &info.output_info;
                    if settings_open && let Ok(mut state)=self.shared.lock(){crate::playback_settings::project_runtime(&info,&mut state.settings_workspace.playback);}
                    let entry = playback
                        .as_ref()
                        .and_then(|s| s.window.as_ref()?.current.as_ref());
                    let track = entry.and_then(|e| e.track.as_ref());
                    let data = self.projected_snapshot.as_ref();
                    let field = |k: &str| data.and_then(|s| s[k].as_str()).unwrap_or("");
                    let number = |k: &str| data.and_then(|s| s[k].as_i64());
                    if stage_visualizer && !info.source.is_empty() && [track.map(|t|t.portable_path.as_str()).unwrap_or(""),field("filePath"),field("streamUrl")].iter().any(|s|!s.is_empty() && (info.source==*s || info.source.replace('\\',"/").eq_ignore_ascii_case(&s.replace('\\',"/")))){
                        self.playing_music.update(cx,|p,_|{
                            let mut meta=p.instrument_metadata().clone();
                            if let Some(bpm)=entry.and_then(|e|rt.app().playback().recording_bpm(&e.track_id,&info.source)){
                                meta.metadata_bpm=Some(bpm);
                            }
                            if info.source_sample_rate>0 {meta.rate=info.source_sample_rate;}
                            if info.source_channels>0 {meta.channels=info.source_channels;}
                            if info.bitrate>0 {meta.bitrate=info.bitrate;}
                            if info.source_bit_depth>0 && (info.codec.starts_with("pcm_") || matches!(info.codec.as_str(),"flac"|"alac"|"ape"|"wavpack"|"tta"|"dsd"|"dst")){meta.depth=info.source_bit_depth;}
                            p.set_instrument_metadata(meta);
                        });
                    }
                    let rate = if info.source_sample_rate > 0 {
                        info.source_sample_rate
                    } else {
                        track
                            .and_then(|t| t.sample_rate)
                            .or_else(|| number("sampleRate"))
                            .unwrap_or(0)
                            .max(0) as u32
                    };
                    let bits = if info.source_bit_depth > 0 {
                        info.source_bit_depth
                    } else {
                        track
                            .and_then(|t| t.bits_per_sample)
                            .or_else(|| number("bitDepth"))
                            .unwrap_or(0)
                            .max(0) as u32
                    };
                    let bps = if info.bitrate > 0 {
                        info.bitrate
                    } else {
                        track
                            .and_then(|t| t.bitrate)
                            .or_else(|| number("bitrate"))
                            .unwrap_or(0)
                            .max(0) as u64
                    };
                    let format = track
                        .map(|t| t.codec.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| field("format"));
                    let codec = if !info.codec.is_empty() {
                        info.codec.as_str()
                    } else if !format.is_empty() {
                        format
                    } else {
                        "PCM"
                    }
                    .to_ascii_uppercase();
                    let provider = track
                        .map(|t| t.source.as_str())
                        .unwrap_or_else(|| field("source"));
                    let has_track=entry.is_some();
                    let live=self.shell.read(cx).model.hifi.open.then(||{
                        let settings=rt.app().settings().shared_snapshot();
                        (settings,self.observed_output_stage.as_ref(),rt.app().resolved_locale())
                    });
                    self.shell.update(cx, |sh, _| {
                        let h = &mut sh.model.hifi;
                        h.sample_rate_hz = if has_track { rate } else { 0 };
                        h.bit_depth = if has_track { bits as u16 } else { 0 };
                        h.bitrate_kbps = if has_track {
                            (bps.saturating_add(500) / 1000).min(u32::MAX as u64) as u32
                        } else {
                            0
                        };
                        h.source_label = if !has_track {
                            "—"
                        } else if provider.is_empty() || provider == "local" {
                            "本地库"
                        } else {
                            provider
                        }
                        .into();
                        h.source_tier =
                            source_quality_tier(has_track, &codec, format, rate, bits, bps).into();
                        h.codec = if has_track { codec } else { "—".into() };
                        h.playback_rate = if info.playback_rate > 0. {
                            info.playback_rate
                        } else {
                            1.
                        };
                        sh.model.hifi.exclusive_mode = out.exclusive;
                        sh.model.hifi.output_released = out.output_released;
                        if let Some(target)=rt.cast_target_label(){
                            sh.model.hifi.output_backend="Cast".into();
                            sh.model.hifi.output_device=target;
                        }else{
                            if !out.actual_backend.is_empty() {sh.model.hifi.output_backend=out.actual_backend.clone();}
                            if !out.actual_device_name.is_empty() {sh.model.hifi.output_device=out.actual_device_name.clone();}
                        }
                        if out.latency_ms > 0.0 {
                            sh.model.hifi.output_latency_text = format!("{:.1} ms", out.latency_ms);
                        }
                        sh.model.hifi.gapless_active = info.gapless_active;
                        sh.model.hifi.dsp_active = info.dsp_active;
                        if let Some((settings,stage,locale))=&live{
                            let rq=serde_json::to_value(settings.audio_processing.resampler_quality).unwrap_or_default();
                            sh.model.hifi.project_signal(&info,format,&settings.audio_processing,settings.audio_exclusive_mode,*locale,*stage,rq.as_str().unwrap_or("native"));
                        }
                    });
                    if let Ok(mut g) = self.shared.lock() {
                        g.dsp_workspace.output_stage.actual_sample_rate_hz =
                            (out.actual_sample_rate > 0).then_some(out.actual_sample_rate);
                        if info.source_sample_rate > 0 {
                            g.dsp_workspace.output_stage.source_sample_rate_hz =
                                Some(info.source_sample_rate);
                        }
                    }
                }
            }
            self.project_secondary_windows(playback.as_deref(), cx);
        } else {
            self.project_secondary_windows(None, cx);
        }
        self.write_audit_state(_window, cx);
    }

    fn write_audit_state(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(path) = &self.audit_path else {
            return;
        };
        let Ok(state) = self.shared.lock() else {
            return;
        };
        let bounds = window.viewport_size();
        let mut audit_data = serde_json::json!({
            "pid": std::process::id(),
            "page": if state.accounts_open{"login"}else{&state.active_page_id},
            "tool": state.active_tool.map(|tool| format!("{tool:?}")),
            "settingsSection": state.settings_workspace.active_section,
            "windowLifecycle": state.settings_workspace.window_lifecycle,
            "trackActivation":state.settings_workspace.track_activation_mode,
            "homePageMode":self.local_pages.read(cx).model.home_page_mode,
            "searchQuery":self.local_pages.read(cx).model.search_query,
            "settingsSearch":state.settings_workspace.search_query,
            "language":state.settings_workspace.language,
            "languageUi":state.settings_workspace.language_ui,
            "settingsSearchSelected":state.settings_workspace.search_selected,
            "settingsAnchor":state.settings_workspace.active_anchor,
            "selection":self.local_pages.read(cx).selection.selected_ranges,
            "trackContext":self.track_context.as_ref().map(|context|serde_json::json!({"trackId":context.clicked.id,"count":context.tracks.len(),"usesSelection":context.uses_selection})),
            "dialog":self.dialogs_host.read(cx).model.active_dialog.map(|kind|if kind==DialogKind::PlaylistAction {self.dialogs_host.read(cx).model.playlist_dialog_mode.title()} else {kind.title()}),
            "playlistSavePending":self.dialogs_host.read(cx).model.playlist_save_pending,
            "playlists":self.local_pages.read(cx).model.playlists,
            "localRoute":self.local_pages.read(cx).model.route,
            "detailSection":self.local_pages.read(cx).model.detail_section,
            "selectedPlaylist":self.local_pages.read(cx).model.selected_playlist,
            "playlistView":self.playlist_view.as_ref().map(|view|serde_json::json!({"id":view.playlist.id,"count":view.entry_ids.len(),"revision":view.playlist.revision,"duration":view.total_duration})),
            "playlistPlaybackPending":self.local_pages.read(cx).model.playlist_playback_pending,
            "diagnosticsOpen": state.settings_workspace.library_diagnostics_open,
            "metadataOpen": state.settings_workspace.music_metadata.open,
            "libraryFolders": state.settings_workspace.library_folders,
            "watchLibrary": state.settings_workspace.watch_library,
            "genreSeparators": state.settings_workspace.genre_separators,
            "genres": self.local_pages.read(cx).model.genres,
            "activeGenre": self.local_pages.read(cx).model.active_genre,
            "menuOpen": self.shell.read(cx).model.menu_open,
            "resetPending": state.settings_workspace.library_reset_pending,
            "resetMessage": state.settings_workspace.library_reset_message,
            "scan": self.runtime.as_ref().map(|rt| rt.app().scan_service().snapshot()),
            "libraryCount": self.library_view.as_ref().and_then(|view| view.lock().ok().map(|view| view.total())),
            "width": bounds.width.as_f32(), "height": bounds.height.as_f32(),
            "error": self.runtime_error,
            "hifi": &self.shell.read(cx).model.hifi,
            "homeEmpty": self.local_pages.read(cx).model.tracks.is_empty(),
            "elements": cx.try_global::<twilight_ui::audit::NativeUiAudit>().map(|audit| &audit.elements),
        });
        audit_data["movie"]=self.movie.audit();
        audit_data["lyricDeck"]=self.lyric_deck.read(cx).audit();audit_data["lyricDeck"]["hiddenForStyle"]=self.shell.read(cx).hifi_hidden_for_lyrics.into();
        audit_data["appearanceRuntime"]=serde_json::json!({"tone":cx.global::<ActiveThemeState>().tone,"accent":cx.global::<ActiveThemeState>().runtime.tokens.get("color.primary.500"),"background":self.shell.read(cx).background_color,"image":self.shell.read(cx).background_image});
            {
                let aw = &state.appearance_workspace;
                audit_data["appearanceWorkspace"] = serde_json::json!({
                    "activeTab": format!("{:?}", aw.active_tab),
                    "activePart": format!("{:?}", aw.active_part),
                    "selectedPresetId": aw.selected_preset_id,
                    "selectedPresetName": aw
                        .selected_profile
                        .as_ref()
                        .map(|p| p.name.clone())
                        .or_else(|| {
                            twilight_ui::workspaces::appearance_workspace::resolve_builtin_preset_from_key(
                                &aw.selected_preset_id,
                            )
                            .map(|p| p.name.clone())
                        })
                        .unwrap_or_else(|| aw.selected_preset_id.clone()),
                    "dirty": aw.dirty,
                    "canUndo": aw.can_undo,
                    "canRedo": aw.can_redo,
                    "is3dPreview": aw.camera.exploded_3d,
                    "backgroundCustomizerOpen": aw.background_customizer_open,
                    "activeStudioDomain": format!("{:?}", aw.studio_domain),
                    "workshopProjectId": aw.workshop.project.id,
                    "workshopDiagnosticCount": aw.workshop.diagnostics.diagnostics.len(),
                    "workshopErrorCount": aw.workshop.diagnostics.errors,
                    "workshopAppliedId": aw.workshop_applied_id,
                    "workshopLivePreview": aw.workshop_live_preview,
                    "fontFamily": aw.font_family,
                    "fontRendering": aw.font_rendering,
                    "uiDensity": aw.ui_density,
                });
                audit_data["settingsAppearance"] = serde_json::json!(&state.settings_workspace.appearance);
            }
            {let value=&state.bar_preview;audit_data["barDraft"]=serde_json::json!({"mode":value.shape,"dirty":state.appearance_workspace.dirty,"material":value.materials[usize::from(self.theme_mode==ThemeMode::Dark)]});}
            {let page=self.playing_music.read(cx);let m=&page.model;
            audit_data["playingStage"]=serde_json::json!({"title":m.track_title,"cover":m.cover_url,"backdrop":page.stage.backdrop,
              "mastered":page.stage.is_artwork_ready(),"staticReady":page.stage.is_static_material_ready(),"read":format!("{:?}",page.stage.lyrics),"offset":m.lyric_offset_seconds,
              "lineCount":m.lines.len(),"firstLines":m.lines.iter().take(6).map(|l|serde_json::json!({"text":l.text,"translation":l.translation,"romanization":l.romanization,"time":l.start_sec})).collect::<Vec<_>>(),
              "position":m.position_sec,"duration":m.duration_sec,"timeChip":twilight_pages::playing_music::format_time_chip(m.position_sec, m.duration_sec),"active":page.controller.playhead.scroll_to_index,"generation":self.playing_lyrics.generation(),"source":self.playing_lyrics.source,"attempt":self.playing_lyrics.attempt,"occurrence":self.playing_lyrics.occurrence,"desktopRead":self.seed_bundle.desktop_lyrics_session.status});}
            let page=self.playing_music.read(cx);
            if page.model.visualizer_open {
                let v=page.instrument_metadata();
                audit_data["instrument"]=serde_json::json!({"title":page.model.track_title,"source":v.source,"quality":v.quality(),"fields":v.fields(),"metadataBpm":v.metadata_bpm,"readout":page.instrument_readout(),"levels":page.instrument_raw_levels(),"active":page.instrument_active(),"hasBar":self.shell.read(cx).model.window.has_player_bar});
            }
            {
                let sh = &self.shell.read(cx).model;
                let pb = &sh.playback;
                let stream_title_str = pb.stream_title.as_deref().unwrap_or("");
                audit_data["playback"] = serde_json::json!({
                    "streamTitle": stream_title_str,
                    "isLive": pb.is_live,
                    "isRadio": pb.is_radio,
                    "waveformBarCount": pb.waveform_peaks.len(),
                });
                audit_data["barRuntime"] = serde_json::json!({
                    "mode": sh.player_bar_mode,
                    "visibility": sh.player_bar_visibility,
                    "revealed": sh.auto_hide_revealed,
                    "spectrumLease": self.spectrum_lease_active,
                    "streamTitle": stream_title_str,
                    "presentation": twilight_shell::player_bar::resolve_player_bar_geometry(sh).presentation,
                });
            }
        {
            let d = &self.dialogs_host.read(cx).model;
            audit_data["metadataConsent"] = serde_json::json!(&d.metadata_consent);
            if let Some(m)=&d.onboarding {audit_data["onboarding"]=serde_json::json!(m);}
            if d.task_center_open {
                audit_data["taskArchive"] = serde_json::json!(&d.task_archive);
            }
        }
        audit_data["metadataSettings"] = serde_json::json!(state.settings_workspace.music_metadata);
        audit_data["searchLibraryDetail"]=self.search_library_target.as_ref().map(|target|serde_json::json!({"id":target.id,"kind":target.kind,"count":self.local_pages.read(cx).library_rows.as_ref().map(|source|source.total)})).unwrap_or_default();
        let album_model = &self.local_pages.read(cx).model;
        audit_data["albumMetadataPreview"] =
            serde_json::to_value(&album_model.album_metadata).unwrap_or_default();
        audit_data["albumRating"] =
            serde_json::to_value(&album_model.album_rating).unwrap_or_default();
        if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::MusicVersions) {
            audit_data["versions"] =
                serde_json::to_value(&self.dialogs_host.read(cx).model.versions)
                    .unwrap_or_default();
        }
        if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::AlbumMetadata) {
            let detail = &self.dialogs_host.read(cx).model.album_rating;
            audit_data["inspectorRating"] = serde_json::to_value(detail).unwrap_or_default();
            if let Some(detail) = detail {
                audit_data["albumRating"]["detail_tags"] =
                    serde_json::to_value(&detail.detail_tags).unwrap_or_default();
            }
            audit_data["releaseBrowser"] =
                serde_json::to_value(&self.dialogs_host.read(cx).model.release_browser)
                    .unwrap_or_default();
        }
        audit_data["albumRatingRevisions"] = serde_json::json!(self.rating_revision_audit());
        audit_data["catalogIndex"] = serde_json::json!(
            self.runtime
                .as_ref()
                .map(|rt| rt.app().catalog_index_status())
        );
        audit_data["albumView"] = serde_json::to_value(&album_model.album_view).unwrap_or_default();
        audit_data["analytics"] = crate::library_projection::build_analytics_audit_json(
            &album_model.analytics_v2,
            &album_model.analytics,
        );
        audit_data["maintenance"] =
            serde_json::to_value(&album_model.maintenance).unwrap_or_default();
        audit_data["maintenanceDialog"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.maintenance).unwrap_or_default();
        audit_data["ncmToplistsCount"] = album_model.ncm_toplists.len().into();
        audit_data["ncmToplistsLoading"] = album_model.ncm_toplists_loading.into();
        audit_data["albumActions"] = serde_json::json!({"all":album_model.album_all_favorited,"message":album_model.album_action_message,"pending":album_model.album_action_pending,"scopeCount":self.album_actions.count()});
        audit_data["playlistDialogError"] = self
            .dialogs_host
            .read(cx)
            .model
            .playlist_dialog_error
            .clone()
            .into();
        audit_data["playlistSearch"] = self
            .local_pages
            .read(cx)
            .model
            .playlist_search_query
            .clone()
            .into();
        audit_data["navigationEditor"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.navigation_editor)
                .unwrap_or_default();
        audit_data["playlistMigration"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.playlist_migration)
                .unwrap_or_default();
        audit_data["artistIdentity"] =
            serde_json::to_value(&self.local_pages.read(cx).model.artist_identity)
                .unwrap_or_default();
        audit_data["queue"] =
            serde_json::to_value(&self.shell.read(cx).model.queue).unwrap_or_default();
        audit_data["queueWorkspace"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.queue_workspace)
                .unwrap_or_default();
        audit_data["commandPalette"] =
            serde_json::to_value(&self.dialogs_host.read(cx).model.command_palette)
                .unwrap_or_default();
        audit_data["dspRack"] = serde_json::to_value(&state.dsp_workspace).unwrap_or_default();
        if self.shell.read(cx).model.window.mv_cinema_active {let p=window.mouse_position();audit_data["cinemaInput"]=serde_json::json!({"hover":window.is_window_hovered(),"point":[f32::from(p.x),f32::from(p.y)],"shown":self.shell.read(cx).model.window.mv_cinema_revealed,"active":window.is_window_active()});}
        if state.active_page_id=="playlists" && let Some(v)=&self.playlist_view && let Some(a)=&v.aggregate{audit_data["aggregateDetail"]=serde_json::json!({"name":v.playlist.name,"error":self.local_pages.read(cx).aggregate_error,"rows":v.entry_ids.len(),"counts":a.counts,"hidden":a.hidden,"selected":a.rows.first().map(|r|&r.selected_source)});}
        audit_data["externalImport"]=self.external_import.read(cx).observed();
        audit_data["importedDetail"]=self.external_detail.read(cx).observed();
        audit_data["providerAccounts"]=self.provider_accounts.read(cx).observed();
        audit_data["artistProfile"]=self.artist_profile.read(cx).observed();
        audit_data["discoveryPages"]=self.discovery_pages.read(cx).observed();
        audit_data["cloudLibrary"]=self.cloud_library.read(cx).observed();
        audit_data["providerLibrary"]=self.provider_library.read(cx).observed();
        if let Some(rt)=&self.runtime && let Some(st)=rt.app().playback().try_snapshot(){audit_data["currentFavorite"]=serde_json::to_value(rt.observe_favorite(st.window.as_ref().and_then(|w|w.current.as_ref()))).unwrap_or_default();}
        audit_data["streaming"] = serde_json::to_value(&state.streaming).unwrap_or_default();
        audit_data["commandQuery"] = self
            .dialogs_host
            .read(cx)
            .model
            .command_query
            .clone()
            .into();
        audit_data["network"] = serde_json::json!({"profiles":state.network_sources.profiles,"loading":state.network_sources.loading,"notice":state.network_sources.notice,"error":state.network_sources.error,"formOpen":state.network_sources.form.show_create_form});
        if self.settings_audio_visible && let Some(views)=&state.settings_audio_panels{
            audit_data["settingsAudio"]=serde_json::json!({"profiles":views[0].read(cx).observed(),"bridge":views[1].read(cx).observed()});
        }
        audit_data["outputExtras"]=self.output_extras.read(cx).observed();
        audit_data["dspDeck"]=serde_json::json!(self.shell.read(cx).model.hifi.dsp);
        audit_data["remoteRunning"] = state.zones.remote.running.into();
        audit_data["navigationPages"] =
            serde_json::to_value(&self.shell.read(cx).model.pages).unwrap_or_default();
        audit_data["expandedGroups"] =
            serde_json::to_value(&self.shell.read(cx).model.expanded_groups).unwrap_or_default();
        let data = audit_data.to_string();
        if data != self.last_audit {
            if let Err(error) = write_audit_file_atomic(path, "frame.tmp", &data) {
                warn!(%error, "cannot write application audit state");
            } else {
                self.last_audit = data;
            }
        }
    }
}

pub(crate) fn write_audit_file_atomic(
    path: &std::path::Path,
    tmp_extension: &str,
    data: &str,
) -> std::io::Result<()> {
    let pending = path.with_extension(tmp_extension);
    write_audit_file_atomic_with(path, &pending, data, |tmp, dst, body| {
        fs::write(tmp, body)?;
        fs::rename(tmp, dst)
    })
}

pub(crate) fn write_audit_file_atomic_with<F>(
    path: &std::path::Path,
    pending: &std::path::Path,
    data: &str,
    mut write_and_rename: F,
) -> std::io::Result<()>
where
    F: FnMut(&std::path::Path, &std::path::Path, &str) -> std::io::Result<()>,
{
    const BACKOFF_MS: [u64; 3] = [1, 2, 4];
    for attempt in 0..=BACKOFF_MS.len() {
        match write_and_rename(pending, path, data) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let retryable = err.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(err.raw_os_error(), Some(5 | 32));
                if retryable && attempt < BACKOFF_MS.len() {
                    std::thread::sleep(Duration::from_millis(BACKOFF_MS[attempt]));
                    continue;
                }
                let _ = fs::remove_file(pending);
                return Err(err);
            }
        }
    }
    unreachable!()
}

impl TwilightDesktopApp {
    fn open_queue_save_playlist_dialog(&mut self, cx: &mut Context<Self>) {
        self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
        let count = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.app().playback().snapshot().window)
            .map(|w| w.queue.total)
            .unwrap_or(0);
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.queue_track_count = count;
            dh.model.queue_save_pending = false;
            dh.model.queue_save_error.clear();
            dh.model.playlist_name_input.clear();
            dh.model.active_dialog = Some(DialogKind::QueueSavePlaylist);
            cx.notify();
        });
    }

    fn confirm_queue_save_playlist_modal(&mut self, cx: &mut Context<Self>) {
        let dm = self.dialogs_host.read(cx).model.clone();
        if dm.active_dialog != Some(DialogKind::QueueSavePlaylist) || dm.queue_save_pending {
            return;
        }
        if self.is_tour_mode {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.active_dialog = None;
                cx.notify();
            });
            return;
        }
        let name = dm.playlist_name_input.trim().to_string();
        if name.is_empty() {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "请输入歌单名称".into();
                cx.notify();
            });
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "播放服务尚未就绪".into();
                cx.notify();
            });
            return;
        };
        let Some(window) = runtime.app().playback().snapshot().window else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "当前队列为空".into();
                cx.notify();
            });
            return;
        };
        self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
        let epoch = self.queue_save_epoch;
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.queue_save_pending = true;
            dh.model.queue_save_error.clear();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
                twilight_core::twilight_db::personal::save_queue_as_playlist(
                    runtime.app().db(),
                    &window.queue.id,
                    window.queue.revision,
                    &name,
                )
                .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(&queue, AppEvent::QueuePlaylistSaved { epoch, result: res });
        })
        .detach();
    }

    fn finish_queue_save_playlist(&mut self, epoch: u64, res: Result<String, String>, cx: &mut Context<Self>) {
        if epoch != self.queue_save_epoch
            || self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::QueueSavePlaylist)
            || !self.dialogs_host.read(cx).model.queue_save_pending
        {
            if res.is_ok() { self.refresh_library(cx); }
            return;
        }
        match res {
            Ok(_) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.queue_save_pending = false;
                    dh.model.queue_save_error.clear();
                    if dh.model.active_dialog == Some(DialogKind::QueueSavePlaylist) {
                        dh.model.active_dialog = None;
                    }
                    cx.notify();
                });
                self.refresh_library(cx);
                let locale = twilight_ui::ActiveLocaleState::current(cx);
                self.push_center_notice(twilight_ui::overlays::GlobalNoticeRequest::new(
                    twilight_ui::overlays::ToastKind::Success,
                    twilight_ui::l(locale, "已将队列存为歌单", "Saved queue as playlist"),
                ), cx);
            }
            Err(err) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.queue_save_pending = false;
                    dh.model.queue_save_error = format!("保存歌单失败：{err}");
                    cx.notify();
                });
            }
        }
    }

    fn handle_ncm_playlist(
        &mut self,
        act: twilight_pages::dialogs::NcmPlaylistAction,
        cx: &mut Context<Self>,
    ) {
        use twilight_pages::dialogs::{NcmPlaylistAction as A, NcmPlaylistMode};
        match act {
            A::UpdateName(name) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.new_name = name;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
            }
            A::SwitchToCreate => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.mode = NcmPlaylistMode::Create;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
            }
            A::ConfirmCreate => {
                let (busy, name) = {
                    let m = &self.dialogs_host.read(cx).model.ncm_playlist;
                    (m.create_busy, m.new_name.trim().to_string())
                };
                if busy {
                    return;
                }
                if name.is_empty() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.ncm_playlist.create_error = "歌单名称须为 1 至 50 个字符".into();
                        cx.notify();
                    });
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.create_busy = true;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if let Some(prev) = self.ncm_playlist_cancel.replace(cancel.clone()) {
                    prev.store(true, std::sync::atomic::Ordering::Release);
                }
                let existing_draft = self.ncm_playlist_draft.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = if let Some(mut draft) = existing_draft {
                        draft.submit(&rt, &name, &cancel).await.map_err(|e| e.to_string())
                    } else {
                        rt.plugin_manager()
                            .invoke_provider(
                                twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID,
                                "ncm",
                                "createPlaylist",
                                &[serde_json::Value::String(name), serde_json::json!({"privacy": 0})],
                                None,
                            )
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    };
                    push_event(
                        &queue,
                        AppEvent::NcmPlaylistSubmitted {
                            is_create: true,
                            result: res,
                        },
                    );
                })
                .detach();
            }
            A::SelectPlaylist(playlist_id) => {
                if self.dialogs_host.read(cx).model.ncm_playlist.add_busy {
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.add_busy = true;
                    dh.model.ncm_playlist.add_error.clear();
                    cx.notify();
                });
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if let Some(prev) = self.ncm_playlist_cancel.replace(cancel.clone()) {
                    prev.store(true, std::sync::atomic::Ordering::Release);
                }
                let existing_draft = self.ncm_playlist_draft.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = if let Some(mut draft) = existing_draft {
                        draft.submit(&rt, "", &cancel).await.map_err(|e| e.to_string())
                    } else {
                        let _ = playlist_id;
                        Err("请先在网易云曲目或歌单页选择要添加的歌曲".into())
                    };
                    push_event(
                        &queue,
                        AppEvent::NcmPlaylistSubmitted {
                            is_create: false,
                            result: res,
                        },
                    );
                })
                .detach();
            }
        }
    }

    fn finish_ncm_playlist_submitted(
        &mut self,
        is_create: bool,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.dialogs_host.update(cx, |dh, cx| {
            let m = &mut dh.model.ncm_playlist;
            if is_create {
                m.create_busy = false;
            } else {
                m.add_busy = false;
            }
            match result {
                Ok(()) => {
                    m.create_error.clear();
                    m.add_error.clear();
                    if is_create {
                        m.create_completed = true;
                    }
                    if dh.model.active_dialog == Some(DialogKind::NcmPlaylist) {
                        dh.model.active_dialog = None;
                    }
                }
                Err(err) => {
                    if is_create {
                        m.create_error = err;
                    } else {
                        m.add_error = err;
                    }
                }
            }
            cx.notify();
        });
        if self.dialogs_host.read(cx).model.active_dialog.is_none() {
            self.ncm_playlist_draft = None;
        }
    }

    fn confirm_login_disclaimer_modal(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            g.login.disclaimer_accepted = true;
        }
        self.dialogs_host.update(cx, |dh, cx| {
            if dh.model.active_dialog == Some(DialogKind::LoginDisclaimer) {
                dh.model.active_dialog = None;
            }
            cx.notify();
        });
        cx.notify();
    }

    fn confirm_workshop_delete_modal(&mut self, cx: &mut Context<Self>) {
        let (project_id, busy) = {
            let m = &self.dialogs_host.read(cx).model.workshop_delete;
            (m.project_id.clone(), m.busy)
        };
        if busy {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = "应用服务尚未就绪".into();
                cx.notify();
            });
            return;
        };
        let sanitized: String = project_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if sanitized.trim_matches('-').is_empty() {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = "无效的工坊项目标识".into();
                cx.notify();
            });
            return;
        }
        let project_path = rt
            .app()
            .paths()
            .data_dir
            .join("theme-workshop")
            .join("projects")
            .join(format!("{sanitized}.json"));
        if project_path.exists()
            && let Err(err) = fs::remove_file(&project_path)
        {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = format!("删除工坊项目失败：{err}");
                cx.notify();
            });
            return;
        }
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.workshop_delete.busy = false;
            dh.model.workshop_delete.error.clear();
            if dh.model.active_dialog == Some(DialogKind::WorkshopDelete) {
                dh.model.active_dialog = None;
            }
            cx.notify();
        });
        self.hydrate_appearance_from_runtime(cx);
    }

    fn handle_zone_modal_action(
        &mut self,
        act: twilight_pages::dialogs::ZoneDialogAction,
        cx: &mut Context<Self>,
    ) {
        use twilight_pages::dialogs::ZoneDialogAction as A;
        self.dialogs_host.update(cx, |dh, cx| {
            let zm = &mut dh.model.zone_modal;
            zm.error.clear();
            match act {
                A::UpdateName(name) => {
                    dh.model.selected_zone_name = name;
                }
                A::UpdateInvitation(inv) => {
                    zm.invitation_input = inv;
                }
                A::PickSuggestion(name) => {
                    dh.model.selected_zone_name = name;
                }
                A::SelectHandoffTarget(tid) => {
                    zm.handoff_target_id = Some(tid);
                    zm.replace_confirmed = false;
                }
                A::ToggleReplace(val) => {
                    zm.replace_confirmed = val;
                }
                A::ToggleResume(val) => {
                    zm.resume_playback = val;
                }
                A::ToggleComposerMember(zid) => {
                    if let Some(pos) = zm.selected_member_ids.iter().position(|id| id == &zid) {
                        zm.selected_member_ids.remove(pos);
                    } else {
                        zm.selected_member_ids.push(zid);
                    }
                }
                A::SetComposerDelay(zid, ms) => {
                    zm.delays_ms.insert(zid, ms);
                }
                A::SelectComposerSource(zid) => {
                    zm.source_zone_id = Some(zid);
                }
            }
            cx.notify();
        });
    }

    fn confirm_m13_zone_modal(&mut self, kind: DialogKind, cx: &mut Context<Self>) {
        let (zm, name_input) = {
            let m = &self.dialogs_host.read(cx).model;
            (m.zone_modal.clone(), m.selected_zone_name.clone())
        };
        if zm.busy {
            return;
        }
        let dialog_state = match kind {
            DialogKind::ZoneConnect => {
                if let Err(err) = zm.validate_connect() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.attempted = true;
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let zone_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Connect {
                    zone_id,
                    invitation_input: zm.invitation_input.clone(),
                    attempted: true,
                    error: None,
                }
            }
            DialogKind::ZoneHandoff => {
                if let Err(err) = zm.validate_handoff() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let source_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Handoff {
                    source_id,
                    target_id: zm.handoff_target_id.clone(),
                    replace_confirmed: zm.replace_confirmed,
                    resume_playback: zm.resume_playback,
                    error: None,
                }
            }
            DialogKind::ZoneRemove => {
                if let Err(err) = zm.validate_remove() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let zone_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Remove {
                    zone_id,
                    error: None,
                }
            }
            DialogKind::SyncGroupComposer => match zm.validate_composer(&name_input) {
                Ok((final_name, src_id)) => {
                    twilight_shell::hub_pages::ZoneDialogState::ComposeGroup {
                        name_input: final_name,
                        selected_member_ids: zm.selected_member_ids.clone(),
                        delays_ms: zm.delays_ms.clone(),
                        source_zone_id: Some(src_id),
                        error: None,
                    }
                }
                Err(err) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
            },
            DialogKind::SyncGroupDissolve => {
                let Some(group_id) = zm
                    .effective_target_group()
                    .map(|g| g.id.clone())
                    .or_else(|| (!zm.target_group_id.is_empty()).then(|| zm.target_group_id.clone()))
                else {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = "未找到目标同步组".into();
                        cx.notify();
                    });
                    return;
                };
                twilight_shell::hub_pages::ZoneDialogState::DissolveGroup {
                    group_id,
                    error: None,
                }
            }
            _ => return,
        };
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.zone_modal.error.clear();
            dh.model.active_dialog = None;
            cx.notify();
        });
        if let Ok(mut g) = self.shared.lock() {
            g.zones.active_dialog = Some(dialog_state);
        }
        self.handle_zones_action(twilight_shell::hub_pages::ZonesAction::SubmitZoneDialog, cx);
    }
}

impl Render for TwilightDesktopApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A removed control (or an explicit blur) leaves no dispatch path to the
        // application's keyboard handler. Restore the body only after the new
        // frame has registered its controls, preserving newly assigned focus.
        let keyboard_root = self.focus_handle.clone();
        window.defer(cx, move |window, cx| {
            if window.focused(cx).is_none_or(|focus| !focus.is_rendered(window)) {
                window.focus(&keyboard_root, cx);
            }
        });
        self.sync_appearance_window_theme(window, cx);
        self.reconcile_sidebar_widget_flyout(window, cx);
        let playback_shell = self.shell.read(cx);
        let playback_overlay = twilight_ui::playback_surface_motion::begin(
            playback_shell.model.window.immersive, playback_shell.model.bar_motion_ms,
            !self.rhine.active && playback_shell.model.active_tool != Some(TitleBarTool::Appearance), window,cx);
        let html_page=matches!(plugins_controller::PLUGIN_OVERLAY_STORE.read().active_experience,Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge{..}));
        let host_panel=(self.rhine.active||self.sdk_collection.is_some()||html_page) && self.shared.lock().is_ok_and(|s|s.active_tool.is_some());
        if self.sdk_focus_pending && let Some(v)=&self.sdk_collection{self.sdk_return_focus=window.focused(cx);v.read(cx).focus.clone().focus(window,cx);self.sdk_focus_pending=false;}
        let console_tone = host_panel.then(|| self.sdk_collection.as_ref().is_some_and(|v|v.read(cx).night()) || self.rhine.view.as_ref()
            .is_some_and(|v| v.read(cx).preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night));
        ActiveThemeState::set_console_theme(window.window_handle().window_id(), console_tone, cx);
        if self.rhine.host_panel!=host_panel {
            use gpui::Focusable;
            self.rhine.host_panel=host_panel;
            if host_panel {
                let focus = self.rhine.console_focus.get_or_insert_with(|| cx.focus_handle());
                window.focus(focus,cx);
            }
            else if let Some(v)=&self.sdk_collection{v.read(cx).focus.clone().focus(window,cx);}
            else if self.rhine.active && let Some(view)=&self.rhine.view {window.focus(&view.read(cx).focus_handle(cx),cx);}
        }
        if self.rhine.focus_pending && let Some(view)=&self.rhine.view {
            use gpui::Focusable;
            self.rhine.return_focus=window.focused(cx);
            window.focus(&view.read(cx).focus_handle(cx),cx);self.rhine.focus_pending=false;
        } else if self.rhine.restore_focus {
            window.focus(self.rhine.return_focus.as_ref().unwrap_or(&self.focus_handle),cx);
            self.rhine.restore_focus=false;
        }
        // Full-window appearance preview renders the underlying page while the
        // editor session remains open. Its responsive geometry follows that page.
        let page_visible = self.shared.lock().is_ok_and(|s| !s.accounts_open
            && !s.playing_page_open
            && (s.active_tool.is_none() || (s.active_tool == Some(TitleBarTool::Appearance)
                && !s.nova_studio_shown()
                && s.appearance_workspace.full_window_preview)));
        let home = page_visible && self.shared.lock().is_ok_and(|s| matches!(s.active_page_id.as_str(),"home"|"local-home"));
        if home {
            let local=&self.local_pages.read(cx).model;
            let variant=twilight_pages::local_pages::resolve_home_variant(local.home_page_mode,local.total_library_tracks,local.preset_id);
            let shell=self.shell.read(cx);let custom=shell.model.custom_layout.is_some();
            let width=window.viewport_size().width.as_f32();
            let geom=shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window,cx));
            let content_width = if geom.custom_grid.is_some() {
                geom.content_rect.width
            } else {
                width - 8.0 - if width > 900.0 && geom.primary_navigation_rect.is_some() {
                    geom.side_menu.bounds.width
                } else {
                    0.0
                }
            };
            let sound_field=variant==twilight_pages::local_pages::HomeVariant::SoundFieldHome;
            let has_bar=if sound_field{content_width-10.<=820.}else{shell.model.window.has_player_bar};
            let bar=geom.player_bar.presentation;
            let wire=|r:twilight_shell::metrics::ShellRect|[r.x,r.y,r.width,r.height];
            let bar_rect=if !has_bar||bar.hidden||(bar.auto_hide&&!shell.model.auto_hide_revealed){None}
                else{geom.custom_grid.as_ref().map(|g|g.player_bar).unwrap_or(Some(geom.player_bar.bounds)).map(wire)};
            let title=Some(wire(geom.custom_grid.as_ref().map(|g|g.title_bar).unwrap_or(geom.title_bar.bounds)));
            let chrome=twilight_pages::local_pages::HomeChrome{bar:bar_rect,title,motion:shell.model.bar_motion_ms>120};
            self.local_pages.update(cx,|p,_|{p.home_host_width=Some(content_width);p.home_chrome=chrome;p.home_bar_yields_transport=bar.hidden || bar.auto_hide;});
            self.shell.update(cx, |s,_|{
                if sound_field {s.model.window.has_player_bar=has_bar;}
                s.model.window.scroll_behind_caption=variant == twilight_pages::local_pages::HomeVariant::LocalHome && !custom;
            });
        } else {
            let library_page=page_visible && self.shared.lock().is_ok_and(|s| matches!(s.active_page_id.as_str(),"allSongs"|"folders"|"albums"|"artists"));
            let local=&self.local_pages.read(cx).model;
            // SongList owns its 68px caption clearance for collection grids as
            // well as tables. Adding the shell's 44px inset moves both the
            // header and every virtual row away from their original position.
            let library_scroll=library_page && matches!(local.detail_section,
                twilight_pages::local_pages::LibraryDetailSection::Tracks
                |twilight_pages::local_pages::LibraryDetailSection::AlbumDetail);
            if page_visible && matches!(local.detail_section,
                twilight_pages::local_pages::LibraryDetailSection::Tracks
                | twilight_pages::local_pages::LibraryDetailSection::AlbumDetail
                | twilight_pages::local_pages::LibraryDetailSection::ArtistDetail
                | twilight_pages::local_pages::LibraryDetailSection::ArtistIdentity)
            {
                let shell = self.shell.read(cx);
                let geom = shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window, cx));
                let bar = geom.player_bar.presentation;
                let wire = |r: twilight_shell::metrics::ShellRect| [r.x, r.y, r.width, r.height];
                let chrome = twilight_pages::local_pages::HomeChrome {
                    bar: (shell.model.window.has_player_bar && !bar.hidden
                        && (!bar.auto_hide || shell.model.auto_hide_revealed))
                        .then(|| {
                            geom.custom_grid.as_ref().map_or(
                                Some(geom.player_bar.bounds),
                                |grid| grid.player_bar,
                            )
                        })
                        .flatten()
                        .map(wire),
                    title: Some(wire(geom.custom_grid.as_ref().map_or(geom.title_bar.bounds, |g| g.title_bar))),
                    motion: shell.model.bar_motion_ms > 120,
                };
                let policy=shell.model.bar_motion_ms;
                self.local_pages.update(cx, |p, _| {p.home_chrome=chrome;p.catalog_motion_ms=policy;});
            }
            let local = &self.local_pages.read(cx).model;
            let genre_mosaic = page_visible
                && self.shared.lock().is_ok_and(|s| s.active_page_id == "genres")
                && local.active_genre.is_none()
                && matches!(local.detail_section,
                    twilight_pages::local_pages::LibraryDetailSection::GenreBrowse
                    | twilight_pages::local_pages::LibraryDetailSection::GenreWorkspace);
        let network_scroll = page_visible
            && self.shared.lock().is_ok_and(|s| matches!(s.active_page_id.as_str(), "network" | "zones"));
            let behind=(library_scroll || genre_mosaic || network_scroll) && self.shell.read(cx).model.custom_layout.is_none();
            if self.shell.read(cx).model.window.scroll_behind_caption!=behind {
                self.shell.update(cx, |s,_|s.model.window.scroll_behind_caption=behind);
            }
        }
        if home {let m=&self.local_pages.read(cx).model;if twilight_pages::local_pages::resolve_home_variant(m.home_page_mode,m.total_library_tracks,m.preset_id)==twilight_pages::local_pages::HomeVariant::LocalHome{self.mount_home_signal(cx);}}
        self.attach_genre_workspaces(cx);self.attach_genre_browser(cx);self.attach_music_focus(cx);
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                audit.elements.clear()
            });
        }
        let dh_m = &self.dialogs_host.read(cx).model;
        let show_dialogs = self.dialogs_host.read(cx).motion.mounted() || self.dialogs_host.read(cx).center_motion.mounted() || dh_m.metadata_consent.visible
            || self.dialogs_host.read(cx).command_palette_mounted()
            || dh_m.active_dialog.is_some()
            || dh_m.file_tags.is_some()
            || dh_m.task_center_open
            || dh_m.experience_flyout_open;
        let page_dialog = dh_m.active_dialog == Some(DialogKind::PlaylistAction)
            && dh_m.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary
            && !dh_m.task_center_open
            && !dh_m.experience_flyout_open
            && !dh_m.metadata_consent.visible;
        let signal_open=self.home_signal.panel.as_ref().is_some_and(|p|p.read(cx).open);
        if !home && signal_open && let Some(panel)=self.home_signal.panel.as_ref(){panel.update(cx,|p,_|p.open=false);}
        let overlay = page_dialog.then(|| self.dialogs_host.clone().into()).or_else(||(home&&signal_open).then(||self.home_signal.layer.clone().map(Into::into)).flatten());
        self.shell
            .update(cx, |shell, _| {shell.page_overlay = overlay; shell.drawer_modal_open=show_dialogs;});

        let mut root = div()
            .id("twilight-desktop-app")
            .on_mouse_move(cx.listener(|s,e:&gpui::MouseMoveEvent,w,cx|{
                if !s.shell.read(cx).model.window.mv_cinema_active{return}
                let y=e.position.y.as_f32();let h=w.viewport_size().height.as_f32();
                let before=s.shell.read(cx).model.window.mv_cinema_revealed;
                let shown=s.cinema.tick(true,Some((e.position.x.as_f32(),y)),h,s.playing_music.read(cx).holds_movie_chrome(),Instant::now());
                // Use the motion event's point: a complete crossing can occur between two audio ticks.
                if shown!=before{s.shell.update(cx,|sh,cx|{sh.model.window.mv_cinema_revealed=shown;cx.notify()});s.playing_music.update(cx,|p,cx|{p.model.mv_chrome_revealed=shown;cx.notify()});cx.notify();}
            }))
            .track_focus(&self.focus_handle)
            // Dialogs are siblings of the shell, so they must inherit the same bundled faces.
            .font(gpui::Font {
                family: cx.global::<ActiveThemeState>().palette.font_family.clone(),
                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..Default::default()
            })
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_up(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, window, cx| { this.handle_browser_history(false, std::time::Instant::now(), window, cx); cx.stop_propagation(); }),
            )
            .on_mouse_up(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| { this.handle_browser_history(true, std::time::Instant::now(), window, cx); cx.stop_propagation(); }),
            )
            .capture_key_down(cx.listener(Self::handle_window_shortcut))
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.sdk_collection.as_ref().map(|v|v.clone().into_any_element()).or_else(||self.rhine.view.as_ref().filter(|_|self.rhine.active).map(|v|v.clone().into_any_element())).unwrap_or_else(||self.shell.clone().into_any_element()));

        if let Some(twilight_shell::hub_pages::ActivePluginExperienceState::HtmlBridge{plugin_id,experience_id,title,..})=plugins_controller::PLUGIN_OVERLAY_STORE.read().active_experience.clone() {
            let events=self.event_queue.clone();
            let page=div().absolute().inset_0().top(px(40.)).bg(cx.global::<ActiveThemeState>().palette.app_bg).flex().flex_col()
                .child(div().h(px(36.)).flex_shrink_0().px_3().flex().items_center().gap_3()
                    .child(twilight_ui::BohrButton::new("html-page-back","返回 Twilight Echo").size(twilight_ui::BohrButtonSize::Sm).on_click(move|_,_,_|push_event(&events,AppEvent::Plugin(twilight_shell::hub_pages::PluginAction::ClosePluginExperience))))
                    .child(title.clone()))
                .child(div().flex_1().min_h_0().child(twilight_shell::html_experience::HtmlExperience::new(plugin_id,experience_id,title,twilight_shell::html_experience::Placement::Page)));
            root=root.child(page);
        }
        if host_panel { root = root.child(self.render_rhine_console(window, cx)); }
        if let Some(v)=&self.sdk_collection {
            let events=self.event_queue.clone();let tone=if v.read(cx).night(){twilight_gpu_fx::rhine::ArchiveTone::Night}else{twilight_gpu_fx::rhine::ArchiveTone::Day};
            root=root.child(rhine_window::render(tone,Arc::new(move|command|push_event(&events,AppEvent::RhineWindow(command)))));
        } else if self.rhine.active && let Some(view) = &self.rhine.view {
            let events = self.event_queue.clone();
            root = root.child(rhine_window::render(view.read(cx).preferences.theme, Arc::new(move |command| {
                push_event(&events, AppEvent::RhineWindow(command));
            })));
        }

        if let Some(editor)=&self.lyric_editor{root=root.child(editor.clone());}
        // Browser-native dialogs retain their top layer (including the scrim) on
        // exit. Ordinary notices remain above DOM overlays, but below a native modal.
        let notices_below_modal=self.dialogs_host.read(cx).native_dialog_above_notices();
        if notices_below_modal {root=root.child(self.render_shell_overlay_host(cx));}
        if (show_dialogs || self.dialogs_host.read(cx).flyout_motion.mounted()) && !page_dialog {
            root = root.child(div().absolute().inset_0().child(self.dialogs_host.clone()));
        }

        if let Some(overlay)=self.backup_overlay(window,cx){root=root.child(overlay);}
        if let Some(overlay)=self.settings_file_overlay(window,cx){root=root.child(overlay);}
        if let Some(overlay)=self.removal_overlay(window,cx){root=root.child(overlay);}
        if !notices_below_modal {root=root.child(self.render_shell_overlay_host(cx));}
        root=root.child(playback_overlay.painter());
        if let Some(welcome)=self.welcome_overlay(){root=root.child(welcome);}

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
    let window_transparency = cx
        .try_global::<crate::desktop_session::SessionContext>()
        .and_then(|ctx| ctx.runtime.as_ref())
        .map(|rt| rt.app().settings().snapshot().window_transparency)
        .unwrap_or(true);
    let window_background = if window_transparency {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(twilight_ui::PRODUCT_NAME.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_owns_titlebar_drag: true,
        is_resizable: true,
        is_minimizable: true,
        window_background,
        window_min_size: Some(cx.primary_display().map_or(size(px(760.),px(692.)), |d|saved_main_window::minimum(d.visible_bounds().size))),
        ..Default::default()
    }
}

fn render_routed_page_content(
    shared: &Arc<Mutex<RenderSharedState>>,
    shell_model: &ShellViewModel,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let live=shared.lock().ok().filter(|s|s.active_tool==Some(TitleBarTool::Appearance)&&!s.nova_studio_shown()&&s.appearance_workspace.full_window_preview).map(|s|s.event_queue.clone());
    let page = render_routed_page_inner(shared,shell_model,geom,live.is_some());
    let page = route_motion::wrap(shared, shell_model, page);
    let page = twilight_ui::playback_surface_motion::route(page);
    if let Some(events)=live {return div().relative().size_full().child(page).child(appearance_controller::full_preview_toolbar(events)).into_any_element()}
    page
}
fn render_routed_page_inner(shared:&Arc<Mutex<RenderSharedState>>,shell_model:&ShellViewModel,geom:&ResolvedShellGeometry,appearance_live:bool)->AnyElement {
    let Ok(snap) = shared.lock() else {
        return div().into_any_element();
    };
    let eq = snap.event_queue.clone();

    if snap.accounts_open && let Some(v)=&snap.provider_accounts{return div().size_full().min_h_0().child(v.clone()).into_any_element();}
    if snap.playing_page_open {
        let pm = snap.playing_music_entity.clone();
        return div().size_full().child(pm).into_any_element();
    }
    if snap.nova_studio_shown() && let Some(v) = &snap.nova_studio {
        return div().size_full().min_h_0().pb(px(geom.player_bar.bottom_clearance_px)).child(v.clone()).into_any_element();
    }

    if let Some(tool) = snap.active_tool.filter(|t| !appearance_live||*t!=TitleBarTool::Appearance) {
        let el: AnyElement = match tool {
            TitleBarTool::Dsp => dsp_workspace_controller::render_dsp_workspace(&snap.dsp_workspace, eq),
            TitleBarTool::Appearance => appearance_controller::render_appearance_workspace(&snap.appearance_workspace, eq,snap.draft_bar.clone().into(),&snap.bar_preview,shell_model),
            TitleBarTool::Settings => {
                let width = if geom.custom_grid.is_none() {
                    shell_model.window.width - geom.frame.content_left_padding
                } else {
                    geom.content_rect.width
                };
                settings_controller::render_settings_workspace(
                    &snap.settings_workspace,
                    eq,
                    width,
                    snap.inline_mini.clone().into(),snap.live_bar.clone(),snap.settings_audio_panels.clone().map(|views|views.map(Into::into)),
                )
            }
            TitleBarTool::Zones => network_controller::render_zones_view(&snap.zones, eq, geom),
            TitleBarTool::Plugins => plugins_controller::render_plugins_view(&snap.plugins, eq, geom),
        };
        return el;
    }

    if snap.imported_id.is_some() && let Some(v)=&snap.external_detail{return div().size_full().min_h_0().child(v.clone()).into_any_element();}
    if matches!(snap.active_page_id.as_str(),"streaming-home"|"discover") && let Some(v)=&snap.discovery_pages{return div().size_full().min_h_0().child(v.clone()).into_any_element();}
    if snap.active_page_id=="cloud" && let Some(v)=&snap.cloud_library{return div().size_full().min_h_0().child(v.clone()).into_any_element();}
    if matches!(snap.active_page_id.as_str(),"library"|"recent") && let Some(v)=&snap.provider_library{return div().size_full().min_h_0().when(snap.active_page_id=="recent",|d|d.pb(px(geom.player_bar.bottom_clearance_px))).child(v.clone()).into_any_element();}
    if let Some((id,p))=&snap.command_page && id==&snap.active_page_id {return p.clone().into_any_element();}
    match snap.active_page_id.as_str() {
        "streaming-home" | "discover" | "library" | "cloud" | "search" => {
            let page=search_controller::render_streaming_view(&snap.streaming, eq, geom);
            if snap.active_page_id=="search" && let Some(editor)=&snap.search_playlist_editor {div().relative().size_full().child(page).child(editor.clone()).into_any_element()}else{page}
        }
        "login" => search_controller::render_login_view(&snap.login, eq, geom),
        "radio" => network_controller::render_radio_view(&snap.radio_podcast, eq, geom),
        "network" => network_controller::render_network_view(&snap.network_sources, eq, geom),
        "zones" => network_controller::render_zones_view(&snap.zones, eq, geom),
        "plugins" => plugins_controller::render_plugins_view(&snap.plugins, eq, geom),
        "rhine-archive" => plugins_controller::render_rhine_view(&snap.rhine_archive, eq, geom),
        _ => div()
            .size_full()
            .child(snap.local_pages_entity.clone())
            .into_any_element(),
    }
}

pub(crate) fn wrap_hub_scrollable(el: AnyElement, geom: &ResolvedShellGeometry) -> AnyElement {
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

fn page_title_for_id<'a>(page_id: &str, model: &'a ShellViewModel) -> &'a str {
    if model.locale == twilight_core::AppLocale::EnUs {
        if let Some(page) = model.pages.iter().find(|p| p.id == page_id) {
            return &page.title;
        }
        return match page_id {
            "local-home" | "home" => "Home",
            "personal-ratings" => "My Ratings",
            "personal-preferences" => "My Preferences",
            "music-versions" => "Track and Album Versions",
            "zones" => "Audio Zones",
            "plugins" => "Extensions",
            "login" => "Accounts",
            "rhine-archive" => "Rhine Lab Archives",
            _ => "Twilight Echo",
        };
    }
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
        "personal-ratings" => "个人评分",
        "personal-preferences" => "个人偏好",
        "music-versions" => "歌曲与专辑版本",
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

pub(crate) fn resolve_production_paths() -> AppCorePaths {
    if let Some(root) = std::env::var_os("TWILIGHT_GPUI_PROFILE") {
        let paths = AppCorePaths::isolated(PathBuf::from(root));
        return if let Some(legacy) = std::env::var_os("TWILIGHT_GPUI_TEST_LEGACY_PROFILE") {
            paths.with_legacy_userdata_dir(PathBuf::from(legacy))
        } else {
            paths
        };
    }
    let (data, cache) = resolve_production_dirs();
    AppCorePaths::from_dirs(data, cache)
}

pub(crate) fn source_quality_tier(
    track: bool,
    codec: &str,
    format: &str,
    rate: u32,
    bits: u32,
    bps: u64,
) -> &'static str {
    if !track {
        "IDLE"
    } else if [codec, format]
        .iter()
        .flat_map(|s| s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_'))
        .any(|w| {
            ["DSF", "DFF", "DSD", "SACD"]
                .iter()
                .any(|name| w.eq_ignore_ascii_case(name))
        })
    {
        "DSD"
    } else if rate >= 88200 || bits >= 24 {
        "HI-RES"
    } else if codec == "ALAC" || (rate >= 44100 && bits >= 16 && bps == 0) {
        "LOSSLESS"
    } else if bps >= 320000 {
        "HIGH"
    } else if bps > 0 {
        "LOSSY"
    } else {
        "STANDARD"
    }
}

#[path="associated_media.rs"] mod associated_media;
pub use associated_media::{build_associated_queue_items,build_associated_queue_items_with_errors};

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod associated_files_tests {
    use super::*;
    use twilight_win32::window_ops::{AssociatedFileEntry, AssociatedFileKind};

    fn silent_wav(path:&std::path::Path){let data=224*8000*2u32;let mut b=Vec::from(&b"RIFF"[..]);b.extend((36+data).to_le_bytes());b.extend(b"WAVEfmt ");b.extend(16u32.to_le_bytes());b.extend(1u16.to_le_bytes());b.extend(1u16.to_le_bytes());b.extend(8000u32.to_le_bytes());b.extend(16000u32.to_le_bytes());b.extend(2u16.to_le_bytes());b.extend(16u16.to_le_bytes());b.extend(b"data");b.extend(data.to_le_bytes());b.resize(44+data as usize,0);fs::write(path,b).unwrap();}

    #[test]
    fn builds_queue_items_for_associated_audio_and_cue_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let flac_path = dir.path().join("demo.wav");
        silent_wav(&flac_path);

        let cue_path = dir.path().join("disc.cue");
        let cue_body = concat!(
            "TITLE \"Sample Disc\"\n",
            "PERFORMER \"Sample Artist\"\n",
            "FILE \"demo.wav\" WAVE\n",
            "  TRACK 01 AUDIO\n",
            "    TITLE \"Opening\"\n",
            "    INDEX 01 00:00:00\n",
            "  TRACK 02 AUDIO\n",
            "    TITLE \"Finale\"\n",
            "    INDEX 01 03:20:00\n",
        );
        fs::write(&cue_path, cue_body).unwrap();

        let items = build_associated_queue_items(&[
            AssociatedFileEntry {
                path: flac_path.clone(),
                kind: AssociatedFileKind::Audio,
            },
            AssociatedFileEntry {
                path: cue_path.clone(),
                kind: AssociatedFileKind::Cue,
            },
        ])
        .expect("build queue items");

        assert_eq!(items.len(), 3);
        let audio_snap: serde_json::Value =
            serde_json::from_str(items[0].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(audio_snap["title"], "demo");
        assert_eq!(audio_snap["filePath"], flac_path.to_string_lossy().as_ref());

        let cue1_snap: serde_json::Value =
            serde_json::from_str(items[1].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(cue1_snap["title"], "Opening");
        assert_eq!(cue1_snap["cueRange"]["startSeconds"], 0.0);
        assert_eq!(cue1_snap["cueRange"]["endSeconds"], 200.0);
    }

    #[test]
    fn build_associated_queue_items_rejects_cue_with_missing_audio_and_preserves_valid_siblings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let flac_path = dir.path().join("valid.wav");
        silent_wav(&flac_path);

        let broken_cue = dir.path().join("broken.cue");
        fs::write(
            &broken_cue,
            concat!(
                "TITLE \"Broken Disc\"\n",
                "FILE \"nonexistent_audio.flac\" WAVE\n",
                "  TRACK 01 AUDIO\n",
                "    TITLE \"Ghost Track\"\n",
                "    INDEX 01 00:00:00\n",
            ),
        )
        .unwrap();

        let err = build_associated_queue_items(&[AssociatedFileEntry {
            path: broken_cue.clone(),
            kind: AssociatedFileKind::Cue,
        }])
        .expect_err("cue referencing non-existent audio must be rejected");
        assert!(err.contains("nonexistent_audio.flac"));

        let (items, errors) = build_associated_queue_items_with_errors(&[
            AssociatedFileEntry {
                path: broken_cue,
                kind: AssociatedFileKind::Cue,
            },
            AssociatedFileEntry {
                path: flac_path,
                kind: AssociatedFileKind::Audio,
            },
        ]);
        assert_eq!(errors.len(), 1);
        assert_eq!(items.len(), 1);
        assert!(items[0].track_id.ends_with("valid.wav"));
    }

    #[test]
    fn bug4_atomic_audit_write_retries_transient_sharing_violations_and_cleans_tmp_on_failure() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dst = dir.path().join("audit.json");
        let tmp = dst.with_extension("frame.tmp");

        let mut attempts = 0usize;
        write_audit_file_atomic_with(&dst, &tmp, "{\"ok\":1}", |t, d, body| {
            attempts += 1;
            fs::write(t, body)?;
            if attempts < 3 {
                return Err(std::io::Error::from_raw_os_error(32));
            }
            fs::rename(t, d)
        })
        .expect("should recover on 3rd attempt");
        assert_eq!(attempts, 3);
        assert_eq!(fs::read_to_string(&dst).unwrap(), "{\"ok\":1}");
        assert!(!tmp.exists());

        let mut fail_attempts = 0usize;
        let err = write_audit_file_atomic_with(&dst, &tmp, "{\"ok\":2}", |t, _d, body| {
            fail_attempts += 1;
            fs::write(t, body)?;
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "locked",
            ))
        })
        .expect_err("must fail after 4 total attempts");
        assert_eq!(fail_attempts, 4);
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!tmp.exists(), ".tmp must be removed after exhausted retries");
    }
}
#[cfg(feature = "visual-tests")]
#[path = "hifi_dsd_software_probe.rs"]
pub mod hifi_dsd_software_probe;
