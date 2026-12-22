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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerExtensionButton {
    pub plugin_id: String,
    pub contribution_id: String,
    pub title: String,
    pub description: String,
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
    #[serde(default = "default_dock_icon")]
    pub icon: twilight_theme::ThemeIconSlot,
    #[serde(default)]
    pub disabled: bool,
}

fn default_dock_icon() -> twilight_theme::ThemeIconSlot { twilight_theme::ThemeIconSlot::NavigationLayers }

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
    /// The playing page brings its own transport and window buttons.
    #[serde(default)]
    pub page_owns_chrome: bool,
    pub has_player_bar: bool,
    pub player_bar_hidden_flag: bool,
    /// Right edge of a docked sidebar the floating player bar keeps clear of, in px. Zero
    /// centres the bar in the whole window. The shell writes it every frame.
    #[serde(default)]
    pub player_inset_left: f32,
}

impl Default for ShellWindowState {
    fn default() -> Self {
        Self {
            width: 1495.0,
            height: 883.0,
            maximized: false,
            fullscreen: false,
            maximize_behavior: MaximizeBehavior::default(),
            close_only: false,
            immersive: false,
            scroll_behind_caption: false,
            mv_cinema_active: false,
            mv_cinema_revealed: true,
            page_owns_chrome: false,
            has_player_bar: true,
            player_bar_hidden_flag: false,
            player_inset_left: 0.0,
        }
    }
}

impl ShellWindowState {
    /// Neither the title bar nor the player bar is drawn over the playing page.
    pub fn hides_chrome(&self) -> bool {
        self.immersive
            && (self.page_owns_chrome || self.mv_cinema_active && !self.mv_cinema_revealed)
    }
}

/// Lightweight playback summary displayed in `PlayerBar`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellPlaybackState {
    /// Ordered, provider-scoped credits from this queue occurrence; empty uses the display artist.
    #[serde(default)]
    pub artist_credits: Vec<(String,Option<serde_json::Value>)>,
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub is_live: bool,
    #[serde(default)]
    pub is_radio: bool,
    #[serde(default)]
    pub stream_title: Option<String>,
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
    #[serde(default)]
    pub waveform_peaks: Vec<f32>,
}

impl Default for ShellPlaybackState {
    fn default() -> Self {
        Self {
            track_id: None,
            artist_credits:Vec::new(),
            title: "Not Playing".to_string(),
            artist: "Twilight Echo".to_string(),
            album: String::new(),
            cover_url: None,
            is_playing: false,
            is_buffering: false,
            is_live: false,
            is_radio: false,
            stream_title: None,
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
            waveform_peaks: Vec::new(),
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
    #[serde(default)]
    pub unavailable: bool,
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
    #[serde(default)]
    pub can_undo: bool,
    #[serde(default)]
    pub undo_label: Option<String>,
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
    #[serde(default)]
    pub signal:crate::hifi_signal::Readout,
    #[serde(default)]
    pub output:crate::hifi_output::Deck,
    #[serde(default)] pub dsp:crate::hifi_dsp::Deck,
    #[serde(default)]
    pub sleep_timer: Option<twilight_core::SleepTimerState>,
    #[serde(default = "default_sleep_minutes")]
    pub sleep_default_minutes: u32,
    #[serde(default)]
    pub source_label: String,
    #[serde(default)]
    pub cover_color: Option<u32>,
    #[serde(default)]
    pub use_cover_theme: bool,
    #[serde(default)]
    pub source_tier: String,
    #[serde(default = "normal_rate")]
    pub playback_rate: f64,
    #[serde(default)]
    pub tools_enabled: bool,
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

fn normal_rate() -> f64 {
    1.
}
fn default_sleep_minutes() -> u32 {
    30
}

impl Default for HifiPanelState {
    fn default() -> Self {
        Self {
            open: false,
            width_px: HIFI_DEFAULT_WIDTH_PX,
            signal:Default::default(),
            output:Default::default(),
            dsp:Default::default(),
            source_label: String::new(),
            cover_color: None,
            use_cover_theme: true,
            source_tier: String::new(),
            playback_rate: 1.,
            sleep_timer: None,
            sleep_default_minutes: default_sleep_minutes(),
            tools_enabled: false,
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
    #[serde(default)]
    pub locale: twilight_core::AppLocale,
    pub runtime_label: String,
    pub theme_mode: ThemeMode,
    pub preset_id: BuiltInThemePresetId,
    pub liquid_glass_chrome: bool,
    pub title_surface: TitleSurfaceKind,
    pub window: ShellWindowState,
    pub custom_layout: Option<ThemeShellLayout>,
    pub active_tool: Option<TitleBarTool>,
    /// The foreground route is a detail page rather than a main navigation destination.
    #[serde(default, skip_serializing)]
    pub secondary_page: bool,
    /// Appearance is showing the app underneath the editor for a live preview.
    #[serde(default, skip_serializing)]
    pub appearance_live_window: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub back_hint: Option<String>,
    pub forward_hint: Option<String>,
    pub menu_open: bool,
    /// Workshop's isolated reference scene hides navigation editing actions.
    #[serde(default)]
    pub appearance_reference_preview: bool,
    /// Every Appearance scene uses inert native window controls, including Adjust.
    #[serde(default)]
    pub titlebar_preview: bool,
    pub side_menu_style: SideMenuStyle,
    pub show_navigation_brand: bool,
    pub active_page_id: String,
    pub expanded_groups: Vec<String>,
    pub pages: Vec<NavigationPageEntry>,
    pub scanning_label: Option<String>,
    pub logged_in_label: Option<String>,
    #[serde(default, skip_serializing)]
    pub logged_in_avatar: Option<String>,
    #[serde(default = "login_hint_default")]
    pub login_button_hint: String,
    pub unread_notices: usize,
    pub active_tasks: usize,
    pub do_not_disturb: bool,
    pub notifications_open: bool,
    pub page_dock_actions: Vec<PageDockActionItem>,
    pub title_center_pills: Vec<PageDockActionItem>,
    pub plugin_title_buttons: Vec<PluginTitleButton>,
    #[serde(default)]
    pub player_extension_buttons: Vec<PlayerExtensionButton>,
    pub player_bar_mode: PlayerBarMode,
    pub playing_page_mode: Option<PlayerBarMode>,
    pub player_bar_visibility: PlayerBarVisibility,
    pub playing_page_visibility: Option<PlayerBarVisibility>,
    pub compact_visualizer_enabled: bool,
    pub player_bar_layout: PlayerBarLayoutSettings,
    /// Independent light/dark overrides for the playback surface.
    #[serde(default)]
    pub player_bar_materials: Option<[twilight_theme::ComponentMaterialSettings;2]>,
    pub auto_hide_reveal_threshold_px: f32,
    pub auto_hide_delay_ms: u32,
    pub auto_hide_revealed: bool,
    #[serde(default="default_bar_motion_ms")]
    pub bar_motion_ms:u32,
    #[serde(default)]
    pub system_reduced_motion:bool,
    pub volume_drawer_open: bool,
    pub queue: QueueDrawerState,
    pub hifi: HifiPanelState,
    pub playback: ShellPlaybackState,
    pub active_route_title: String,
    #[serde(default)]
    pub active_surface_empty: bool,
    #[serde(default)]
    pub active_surface_loading: bool,
    #[serde(default)]
    pub active_surface_done: bool,
}

fn default_bar_motion_ms()->u32{280}
fn login_hint_default() -> String {
    twilight_core::i18n::translate(twilight_core::AppLocale::default(), "titlebar.login.default")
}

impl ShellViewModel {
    pub(crate) fn is_secondary_page(&self) -> bool {
        self.secondary_page
            || self.active_tool.is_some_and(|tool| {
                tool != TitleBarTool::Appearance || !self.appearance_live_window
            })
    }

    pub fn allows_primary_navigation(&self) -> bool {
        !self.is_secondary_page() && !self.window.immersive && !self.window.close_only
    }
}

impl Default for ShellViewModel {
    fn default() -> Self {
        Self {
            locale: twilight_core::AppLocale::default(),
            runtime_label: "Twilight Echo GPUI".to_string(),
            theme_mode: ThemeMode::Dark,
            preset_id: BuiltInThemePresetId::TwilightEchoDefault,
            liquid_glass_chrome: false,
            title_surface: TitleSurfaceKind::Default,
            window: ShellWindowState::default(),
            custom_layout: None,
            active_tool: None,
            secondary_page: false,
            appearance_live_window: false,
            can_go_back: false,
            can_go_forward: false,
            back_hint: None,
            forward_hint: None,
            menu_open: true,
            appearance_reference_preview: false,
            titlebar_preview: false,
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
            logged_in_avatar: None,
            login_button_hint: login_hint_default(),
            unread_notices: 0,
            active_tasks: 0,
            do_not_disturb: false,
            notifications_open: false,
            page_dock_actions: Vec::new(),
            title_center_pills: Vec::new(),
            plugin_title_buttons: Vec::new(),
            player_extension_buttons: Vec::new(),
            player_bar_mode: PlayerBarMode::Standard,
            playing_page_mode: None,
            player_bar_visibility: PlayerBarVisibility::Visible,
            playing_page_visibility: None,
            compact_visualizer_enabled: true,
            player_bar_layout: PlayerBarLayoutSettings::default(),
            player_bar_materials:None,
            auto_hide_reveal_threshold_px: 120.0,
            auto_hide_delay_ms: 900,
            auto_hide_revealed: true,
            bar_motion_ms:default_bar_motion_ms(),
            system_reduced_motion:false,
            volume_drawer_open: false,
            queue: QueueDrawerState::default(),
            hifi: HifiPanelState::default(),
            playback: ShellPlaybackState::default(),
            active_route_title: "Home".to_string(),
            active_surface_empty: false,
            active_surface_loading: false,
            active_surface_done: false,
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
    TogglePlayingPage,
    OpenPlaybackArtist { occurrence: String, name: String, native_id: Option<serde_json::Value> },
    ExitPlayingPage,
    TogglePlayPause,
    PreviousTrack,
    NextTrack,
    SeekRatio(f32),
    ToggleFavorite,
    ToggleOccurrenceFavorite(String),
    CyclePlayMode,
    ToggleVolumeDrawer,
    SetVolume(f32),
    StepVolume(i32),
    SetVolumeUnity,
    ToggleMute,
    ToggleQueueDrawer,
    DismissPlaybackDrawers,
    QueuePlayEntry(String),
    QueueRemoveEntry(String),
    QueueAddEntryToPlaylist { queue_id: String, revision: u64, entry_id: String },
    QueueEditEntry {
        queue_id: String,
        revision: u64,
        entry_id: String,
        edit: QueueRowEdit,
    },
    QueueClear,
    QueueUndo {
        queue_id: String,
        revision: u64,
    },
    QueueRefresh,
    QueueLocateCurrent,
    QueueSavePlaylist,
    QueueOpenSessions,
    ToggleHifiPanel,
    CyclePlaybackRate,
    OpenPlaybackSettings,
    RunPlayerExtension { plugin_id:String, contribution_id:String },
    SelectHifiTab(HifiPanelTab),
    SignalSwitch(crate::hifi_signal::Switch,bool),
    HifiOutput(crate::hifi_output::Action),
    SleepTimer {
        expected: Option<twilight_core::SleepTimerState>,
        selection: Option<(twilight_core::SleepTimerMode, u32)>,
    },
    ResizeHifiPanel(f32),
    ToggleDesktopLyrics,
    OpenEqualizer,
    OpenDspSettings,
    DspDeck(crate::hifi_dsp::Action),
    OpenMiniPlayer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueRowEdit {
    Play,
    Remove,
    Duplicate { next: bool },
    MoveBefore(Option<String>),
    MoveBy(i32),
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
    pub(crate) volume_dismiss: Arc<Mutex<(Option<crate::metrics::ShellRect>, bool)>>,
    pub(crate) volume_wheel: Arc<Mutex<crate::volume_dial::WheelGesture>>,
    pub progress_track_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub progress_dragging: Arc<Mutex<bool>>,
    /// Standard mode previews locally and commits once on pointer release.
    pub(crate) progress_preview: Arc<Mutex<Option<ProgressPreview>>>,
    pub(crate) progress_owner: Arc<Mutex<Option<(Option<String>, Option<String>, PlayerBarMode)>>>,
    pub hifi_resize_drag: Arc<Mutex<Option<(f32, f32)>>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProgressPreview {
    pub ratio: f32,
    pub bounds: Bounds<Pixels>,
}
