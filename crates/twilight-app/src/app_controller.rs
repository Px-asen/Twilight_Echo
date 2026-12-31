//! Full production Twilight Echo GPUI controller (`TwilightDesktopApp`),
//! integrating `TwilightRuntime` (`twilight-core`), all 18 `NavigationPageTarget` routes,
//! all 26 modal dialogs + `CommandPalette`, live audio/visualizer telemetry,
//! `twilight-win32` desktop integrations, secondary companion windows,
//! and the 32-scene `--screenshot-tour` state driver.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod audit;
mod bootstrap;
mod dialog_actions;
mod dispatch;
mod events;
mod live_state;
#[cfg(feature = "frame-metrics")]
mod motion_tour;
#[cfg(feature = "frame-metrics")]
pub use motion_tour::run_motion_tour;
mod navigation;
mod playback_projection;
mod playlist_dialogs;
mod render;
mod shell_actions;
mod shell_chrome;
mod tour;
mod transport;

pub(crate) use audit::write_audit_file_atomic;
#[cfg(test)]
use audit::write_audit_file_atomic_with;
pub(crate) use bootstrap::resolve_production_paths;
pub(crate) use events::push_event;
pub use events::{AppEvent, AppEventQueue, SharedEventQueue};
use navigation::page_title_for_id;
pub(crate) use playback_projection::{clicked_playback, source_quality_tier};
pub use render::main_window_options;
use render::render_routed_page_content;
pub(crate) use render::wrap_hub_scrollable;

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
pub(crate) use twilight_nova_studio::background_assets;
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
#[cfg(all(windows,feature="visual-tests"))]
#[path="playing_layout_probe.rs"] pub mod playing_layout_probe;
#[cfg(feature="visual-tests")] #[path="default_home_probe.rs"] pub mod default_home_probe;
#[cfg(feature="visual-tests")] #[path="builtins_probe.rs"] pub mod builtins_probe;
#[cfg(feature="visual-tests")] #[path="compact_bar_probe.rs"] pub mod compact_bar_probe;
#[cfg(feature="visual-tests")] #[path="chrome_probe.rs"] pub mod chrome_probe;
#[cfg(feature="visual-tests")] #[path="keyboard_probe.rs"] pub mod keyboard_probe;
#[cfg(all(windows,feature="visual-tests"))]
#[path="track_switch_probe.rs"] pub mod track_switch_probe;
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

#[path="route_motion.rs"] mod route_motion;

/// Thread-safe snapshot of models rendered inside `AppShellView::content_renderer`.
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
            && !self.appearance_workspace.pending_leave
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
    /// Focus was last moved with Tab or the arrow keys, not left behind by a click.
    pub(crate) keyboard_focus: bool,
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
    playlist_picker: Option<Entity<crate::playlist_picker::Picker>>,
    playlist_tools: Option<Entity<crate::playlist_tools::Panel>>,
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
    spectrum_presented: Option<audio_presentation::Demand>,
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
    /// The next committed playback state needs a full projection, even if it looks unchanged.
    playback_stale: bool,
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

#[path="associated_media.rs"] mod associated_media;
pub use associated_media::{build_associated_queue_items,build_associated_queue_items_with_errors};

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod associated_files_tests;

#[cfg(feature = "visual-tests")]
#[path = "hifi_dsd_software_probe.rs"]
pub mod hifi_dsd_software_probe;
