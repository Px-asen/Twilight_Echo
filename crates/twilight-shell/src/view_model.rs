//! Pure shell view-model state and action callbacks decoupled from runtime services.

use crate::drawers::HIFI_DEFAULT_WIDTH_PX;
use crate::player_bar::{PlayerBarLayoutSettings, PlayerBarMode, PlayerBarVisibility};
use crate::side_menu::SideMenuStyle;
use crate::title_bar::{MaximizeBehavior, TitleBarTool, TitleSurfaceKind};
use gpui::{Bounds, Pixels};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use twilight_theme::ThemeMode;
use twilight_theme::layout::ThemeShellLayout;
use twilight_theme::presets::BuiltInThemePresetId;

/// Navigation page entry displayed inside `SideMenu`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationPageEntry {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub group_id: Option<String>,
    pub group_title: Option<String>,
    pub custom_icon: Option<String>,
    pub visible: bool,
}

/// Optional plugin button pinned to the `TitleBar` tool cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTitleButton {
    pub plugin_id: String,
    pub button_id: String,
    pub title: String,
    pub active: bool,
}

/// Action entry rendered by `PageDock` inside the titlebar tool strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageDockActionItem {
    pub id: String,
    pub title: String,
    pub active: bool,
}

/// Window state driving chrome materials, insets, and responsive rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellWindowState {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    pub fullscreen: bool,
    pub maximize_behavior: MaximizeBehavior,
    pub close_only: bool,
    pub immersive: bool,
    pub scroll_behind_caption: bool,
    pub mv_cinema_active: bool,
    pub mv_cinema_revealed: bool,
    pub has_player_bar: bool,
    pub player_bar_hidden_flag: bool,
}

impl Default for ShellWindowState {
    fn default() -> Self {
        Self {
            width: 1495.0,
            height: 883.0,
            maximized: false,
            fullscreen: false,
            maximize_behavior: MaximizeBehavior::Maximize,
            close_only: false,
            immersive: false,
            scroll_behind_caption: false,
            mv_cinema_active: false,
            mv_cinema_revealed: true,
            has_player_bar: true,
            player_bar_hidden_flag: false,
        }
    }
}

/// Lightweight playback summary displayed in `PlayerBar`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellPlaybackState {
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub is_live: bool,
    pub is_favorite: bool,
    pub favorite_supported: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub volume: f32,
    pub muted: bool,
    pub play_mode: PlayModeKind,
    pub desktop_lyrics_on: bool,
    pub attached_lyric_mode: bool,
    pub attached_lyric_line: Option<String>,
    pub spectrum: Vec<f32>,
    pub waveform: Vec<f32>,
}

impl Default for ShellPlaybackState {
    fn default() -> Self {
        Self {
            track_id: None,
            title: "Not Playing".to_string(),
            artist: "Twilight Echo".to_string(),
            album: String::new(),
            cover_url: None,
            is_playing: false,
            is_buffering: false,
            is_live: false,
            is_favorite: false,
            favorite_supported: true,
            position_sec: 0.0,
            duration_sec: 0.0,
            volume: 0.72,
            muted: false,
            play_mode: PlayModeKind::ListLoop,
            desktop_lyrics_on: false,
            attached_lyric_mode: false,
            attached_lyric_line: None,
            spectrum: Vec::new(),
            waveform: Vec::new(),
        }
    }
}

/// Playback sequence mode mirrored by the player bar mode button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlayModeKind {
    Sequential,
    #[default]
    ListLoop,
    RepeatOne,
    Shuffle,
    Heart,
}

impl PlayModeKind {
    /// Human-readable short badge for the control button.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sequential => "Seq",
            Self::ListLoop => "Loop",
            Self::RepeatOne => "One",
            Self::Shuffle => "Shuf",
            Self::Heart => "Heart",
        }
    }
}

/// Single row DTO in the virtualized playback queue drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueRowViewModel {
    pub index: usize,
    pub track_id: String,
    pub queue_entry_id: String,
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
}

/// Queue drawer presentation state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct QueueDrawerState {
    pub open: bool,
    pub queue_id: String,
    pub revision: u64,
    pub total: usize,
    pub current_index: Option<usize>,
    pub selected_entry_id: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
    pub rows: Vec<QueueRowViewModel>,
}

/// Diagnostic badge rendered inside `PlayerHifiPanel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HifiStatusTone {
    Success,
    Warning,
    Muted,
}

/// Status badge item inside `PlayerHifiPanel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HifiStatusChip {
    pub label: String,
    pub tone: HifiStatusTone,
    pub tooltip: Option<String>,
}

/// Active section tab inside the right-hand `PlayerHifiPanel` rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HifiPanelTab {
    #[default]
    SignalPath,
    Output,
    Dsp,
    Tools,
    Lyrics,
}

/// Right-hand sliding HiFi signal console state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HifiPanelState {
    pub open: bool,
    pub width_px: f32,
    pub active_tab: HifiPanelTab,
    pub exclusive_mode: bool,
    pub output_released: bool,
    pub sample_rate_hz: u32,
    pub bit_depth: u16,
    pub bitrate_kbps: u32,
    pub codec: String,
    pub output_backend: String,
    pub output_device: String,
    pub output_chain_summary: String,
    pub output_latency_text: String,
    pub gapless_active: bool,
    pub dsp_active: bool,
    pub replay_gain_mode: String,
    pub chips: Vec<HifiStatusChip>,
}

impl Default for HifiPanelState {
    fn default() -> Self {
        Self {
            open: false,
            width_px: HIFI_DEFAULT_WIDTH_PX,
            active_tab: HifiPanelTab::SignalPath,
            exclusive_mode: false,
            output_released: false,
            sample_rate_hz: 48_000,
            bit_depth: 24,
            bitrate_kbps: 1411,
            codec: "PCM".to_string(),
            output_backend: "WASAPI".to_string(),
            output_device: "Default Audio Device".to_string(),
            output_chain_summary: "48 kHz -> 24-bit Float -> WASAPI".to_string(),
            output_latency_text: "12.0 ms".to_string(),
            gapless_active: true,
            dsp_active: false,
            replay_gain_mode: "Off".to_string(),
            chips: Vec::new(),
        }
    }
}

/// All user-facing shell state supplied into `AppShellView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellViewModel {
    pub runtime_label: String,
    pub theme_mode: ThemeMode,
    pub preset_id: BuiltInThemePresetId,
    pub liquid_glass_chrome: bool,
    pub title_surface: TitleSurfaceKind,
    pub window: ShellWindowState,
    pub custom_layout: Option<ThemeShellLayout>,
    pub active_tool: Option<TitleBarTool>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub back_hint: Option<String>,
    pub forward_hint: Option<String>,
    pub menu_open: bool,
    pub side_menu_style: SideMenuStyle,
    pub show_navigation_brand: bool,
    pub active_page_id: String,
    pub expanded_groups: Vec<String>,
    pub pages: Vec<NavigationPageEntry>,
    pub scanning_label: Option<String>,
    pub logged_in_label: Option<String>,
    pub unread_notices: usize,
    pub active_tasks: usize,
    pub do_not_disturb: bool,
    pub notifications_open: bool,
    pub page_dock_actions: Vec<PageDockActionItem>,
    pub title_center_pills: Vec<PageDockActionItem>,
    pub plugin_title_buttons: Vec<PluginTitleButton>,
    pub player_bar_mode: PlayerBarMode,
    pub playing_page_mode: Option<PlayerBarMode>,
    pub player_bar_visibility: PlayerBarVisibility,
    pub playing_page_visibility: Option<PlayerBarVisibility>,
    pub compact_visualizer_enabled: bool,
    pub player_bar_layout: PlayerBarLayoutSettings,
    pub auto_hide_reveal_threshold_px: f32,
    pub auto_hide_delay_ms: u32,
    pub auto_hide_revealed: bool,
    pub volume_drawer_open: bool,
    pub queue: QueueDrawerState,
    pub hifi: HifiPanelState,
    pub playback: ShellPlaybackState,
    pub active_route_title: String,
}

impl Default for ShellViewModel {
    fn default() -> Self {
        Self {
            runtime_label: "Twilight Echo GPUI".to_string(),
            theme_mode: ThemeMode::Dark,
            preset_id: BuiltInThemePresetId::TwilightEchoDefault,
            liquid_glass_chrome: true,
            title_surface: TitleSurfaceKind::Default,
            window: ShellWindowState::default(),
            custom_layout: None,
            active_tool: None,
            can_go_back: false,
            can_go_forward: false,
            back_hint: None,
            forward_hint: None,
            menu_open: true,
            side_menu_style: SideMenuStyle::Expanded,
            show_navigation_brand: false,
            active_page_id: "home".to_string(),
            expanded_groups: vec!["local".to_string()],
            pages: vec![
                NavigationPageEntry {
                    id: "home".to_string(),
                    title: "Home".to_string(),
                    icon: "navigation.home".to_string(),
                    group_id: None,
                    group_title: None,
                    custom_icon: None,
                    visible: true,
                },
                NavigationPageEntry {
                    id: "allSongs".to_string(),
                    title: "Songs".to_string(),
                    icon: "navigation.songs".to_string(),
                    group_id: Some("local".to_string()),
                    group_title: Some("Library".to_string()),
                    custom_icon: None,
                    visible: true,
                },
                NavigationPageEntry {
                    id: "albums".to_string(),
                    title: "Albums".to_string(),
                    icon: "navigation.albums".to_string(),
                    group_id: Some("local".to_string()),
                    group_title: Some("Library".to_string()),
                    custom_icon: None,
                    visible: true,
                },
            ],
            scanning_label: None,
            logged_in_label: None,
            unread_notices: 0,
            active_tasks: 0,
            do_not_disturb: false,
            notifications_open: false,
            page_dock_actions: Vec::new(),
            title_center_pills: Vec::new(),
            plugin_title_buttons: Vec::new(),
            player_bar_mode: PlayerBarMode::Standard,
            playing_page_mode: None,
            player_bar_visibility: PlayerBarVisibility::Visible,
            playing_page_visibility: None,
            compact_visualizer_enabled: true,
            player_bar_layout: PlayerBarLayoutSettings::default(),
            auto_hide_reveal_threshold_px: 120.0,
            auto_hide_delay_ms: 900,
            auto_hide_revealed: true,
            volume_drawer_open: false,
            queue: QueueDrawerState::default(),
            hifi: HifiPanelState::default(),
            playback: ShellPlaybackState::default(),
            active_route_title: "Home".to_string(),
        }
    }
}

/// Strongly-typed intents emitted by shell widgets toward M3 `AppCore` orchestration.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellAction {
    NavigateBack,
    NavigateForward,
    ToggleMenu,
    SelectPage(String),
    ToggleGroup(String),
    OpenImportDialog,
    OpenNavigationEditor,
    OpenLogin,
    OpenTool(TitleBarTool),
    TriggerPageDock(String),
    TogglePluginFlyout(String),
    ToggleNotifications,
    WindowMinimize,
    WindowMaximizeOrRestore,
    WindowClose,
    OpenPlayingPage,
    ExitPlayingPage,
    TogglePlayPause,
    PreviousTrack,
    NextTrack,
    SeekRatio(f32),
    ToggleFavorite,
    CyclePlayMode,
    ToggleVolumeDrawer,
    SetVolume(f32),
    SetVolumeUnity,
    ToggleMute,
    ToggleQueueDrawer,
    QueuePlayEntry(String),
    QueueRemoveEntry(String),
    QueueClear,
    QueueRefresh,
    QueueLocateCurrent,
    QueueSavePlaylist,
    QueueOpenSessions,
    ToggleHifiPanel,
    SelectHifiTab(HifiPanelTab),
    ResizeHifiPanel(f32),
    ToggleDesktopLyrics,
    OpenEqualizer,
    OpenMiniPlayer,
}

/// Callback slot allowing M3 to subscribe to every shell interaction cleanly.
pub type ShellActionHandler = Arc<dyn Fn(&ShellAction) + Send + Sync>;

/// Event callback bundle passed to `AppShellView::with_model`.
#[derive(Clone, Default)]
pub struct ShellActions {
    pub on_action: Option<ShellActionHandler>,
}

impl std::fmt::Debug for ShellActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellActions")
            .field("has_handler", &self.on_action.is_some())
            .finish()
    }
}

impl ShellActions {
    /// Constructs a callback bundle backed by a closure/function handler.
    pub fn with_handler(handler: impl Fn(&ShellAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(handler)),
        }
    }

    /// Invokes the handler if attached.
    pub fn dispatch(&self, action: &ShellAction) {
        if let Some(handler) = &self.on_action {
            handler(action);
        }
    }
}

/// Persistent pointer-drag bounds & drag flags held on `AppShellView` across re-renders.
#[derive(Debug, Clone, Default)]
pub struct ShellInteractionState {
    pub volume_track_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub volume_dragging: Arc<Mutex<bool>>,
    pub progress_track_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub progress_dragging: Arc<Mutex<bool>>,
    pub hifi_resize_drag: Arc<Mutex<Option<(f32, f32)>>>,
}
