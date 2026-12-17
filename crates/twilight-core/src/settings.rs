//! Typed `AppSettings` v2 configuration store, defaults, validation/clamping rules,
//! and atomic `.tmp/.bak/.corrupt` persistence backed by `twilight_media::atomic_json`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tae::dsp::DspScene;

use tae::types::{AudioProcessingSettings, AutoMixMode, OutputBackend, OutputConfig};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_theme::{
    AppBackgroundSettings, AppearanceLayersSettings, CardAppearanceSettings, LiquidGlassSettings,
    SurfaceMaterial, ThemeMode, ThemeSelection, ThemeWindowInheritance, default_appearance_layers,
};

use crate::error::CoreResult;
use crate::i18n::{AppLocale, LanguagePreference, pick, resolve_locale};

/// Maximum persisted size accepted for `settings.json` (`2 MiB`).
pub const MAX_SETTINGS_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Default software master volume matching `DEFAULT_SOFTWARE_VOLUME = 0.7`.
pub const DEFAULT_SOFTWARE_VOLUME: f64 = 0.7;

/// Main window close button behavior (`quit | tray | miniPlayer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseWindowBehavior {
    /// Exit application cleanly.
    #[default]
    Quit,
    /// Hide to Windows notification tray.
    Tray,
    /// Switch to floating mini-player window.
    MiniPlayer,
}

/// Auto-entry trigger for Afterglow low-memory background playback mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterglowAutoEntry {
    /// Manual Afterglow entry only.
    #[default]
    Off,
    /// Enter Afterglow automatically when minimized.
    Minimize,
    /// Enter Afterglow automatically when hidden to tray.
    Hide,
    /// Enter Afterglow automatically on minimize or hide.
    MinimizeOrHide,
}

/// Startup home landing page preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupHomePage {
    /// Local library home dashboard.
    #[default]
    Local,
    /// Streaming home discovery page.
    Streaming,
}

/// Which generation of the interface the user runs (`nova | classic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrontendEdition {
    /// The Echo interface: flat colour fields, poster typography, artwork-led pages.
    #[default]
    Nova,
    /// The card-based interface that shipped before Nova.
    Classic,
}

/// Welcome screen revision shipped with this build; lower stored values replay it once.
pub const WELCOME_REVISION: u32 = 1;

/// Effective home page routing mode (`auto | local | streaming`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HomePageMode {
    /// Switch automatically based on signed-in streaming state / local content.
    #[default]
    Auto,
    /// Always use local home.
    Local,
    /// Always use streaming home.
    Streaming,
}

/// Track row click activation behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackActivationMode {
    /// Single click plays track.
    #[default]
    SingleClick,
    /// Double click plays track; single click selects.
    DoubleClick,
}

/// Motion / spring animation policy (`system | full | reduced | off`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionPreference {
    /// Follow host OS reduced-motion accessibility preference.
    #[default]
    System,
    /// Enable all spring transitions and parallax shaders.
    Full,
    /// Subtle fades only.
    Reduced,
    /// Disable animated transitions completely.
    Off,
}

impl MotionPreference {
    /// Resolves [`MotionPreference`] given whether the host OS prefers reduced motion.
    pub const fn resolve(self, os_prefers_reduced: bool) -> Self {
        match self {
            Self::System => {
                if os_prefers_reduced {
                    Self::Reduced
                } else {
                    Self::Full
                }
            }
            other => other,
        }
    }
}

/// UI list/table row density.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiDensity {
    /// Dense layout for large tables.
    Compact,
    /// Default balanced Bohr spacing.
    #[default]
    Standard,
    /// Relaxed spacious layout.
    Comfortable,
}

/// Now-playing full-screen background renderer style (`fluid | blur | solid`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NowPlayingBackground {
    /// Multi-pass GPU OkLab fluid artwork canvas.
    Fluid,
    /// Static blurred cover backdrop.
    #[default]
    Blur,
    /// Solid tinted surface.
    Solid,
}

/// Parameters controlling the GPU fluid now-playing shader.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NowPlayingFluidSettings {
    /// Flow speed multiplier clamped to `[0.25, 2.5]`.
    pub speed: f64,
    /// Sub-bass audio reactive energy surge.
    pub audio_reactive: bool,
}

impl Default for NowPlayingFluidSettings {
    fn default() -> Self {
        Self {
            speed: 1.0,
            audio_reactive: true,
        }
    }
}

/// Startup playback session restoration mode (`off | track | trackAndPosition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackResumeMode {
    /// Start idle with no automatic restore.
    #[default]
    Off,
    /// Restore active queue + track paused at `0.0s`.
    Track,
    /// Restore active queue + track paused at exact last position.
    TrackAndPosition,
}

/// Behavior of the Previous Track transport button (`restart | previous`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviousButtonAction {
    /// Restart track when elapsed > 3s, otherwise jump to previous.
    #[default]
    Restart,
    /// Always jump directly to the previous queue entry.
    Previous,
}

/// Default playback order mode stored in settings (`sequential | listLoop | repeat | shuffle | heart`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackOrderMode {
    /// Linear playback stopping at end of queue.
    #[default]
    Sequential,
    /// Wrap continuously at queue boundaries.
    ListLoop,
    /// Repeat active track indefinitely.
    Repeat,
    /// Shuffled queue order.
    Shuffle,
    /// Personalized Heartbeat / AI DJ mode.
    Heart,
}

/// NetEase streaming preferred bitrate tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NcmPlaybackQuality {
    /// Automatic selection.
    #[default]
    Auto,
    /// 128 kbps MP3.
    Standard,
    /// 320 kbps high quality.
    Exhigh,
    /// FLAC CD lossless.
    Lossless,
    /// Hi-Res / Dolby Master.
    Hires,
}

/// Streaming audio disk cache policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamingAudioCachePolicy {
    /// Do not retain remote stream chunks.
    Off,
    /// Cache encrypted/indexed segments per provider policy.
    #[default]
    Provider,
}

/// Outbound network proxy selection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyMode {
    /// Probe OS / environment proxy automatically.
    #[default]
    Auto,
    /// Explicit host/port proxy.
    Custom,
    /// Direct connection only.
    Off,
}

/// Global Win32 hotkey binding accelerators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GlobalShortcutSettings {
    /// Volume up accelerator.
    pub volume_up: String,
    /// Volume down accelerator.
    pub volume_down: String,
    /// Previous track accelerator.
    pub previous: String,
    /// Next track accelerator.
    pub next: String,
    /// Play/pause toggle accelerator.
    pub play_pause: String,
    /// Show/hide desktop lyrics overlay accelerator.
    pub toggle_desktop_lyrics: String,
    /// Toggle click-through lock on desktop lyrics.
    pub toggle_desktop_lyrics_lock: String,
}

impl Default for GlobalShortcutSettings {
    fn default() -> Self {
        Self {
            volume_up: "CommandOrControl+Alt+Up".to_string(),
            volume_down: "CommandOrControl+Alt+Down".to_string(),
            previous: "CommandOrControl+Alt+Left".to_string(),
            next: "CommandOrControl+Alt+Right".to_string(),
            play_pause: "CommandOrControl+Alt+Space".to_string(),
            toggle_desktop_lyrics: "CommandOrControl+Alt+D".to_string(),
            toggle_desktop_lyrics_lock: "CommandOrControl+Alt+L".to_string(),
        }
    }
}

/// Persisted disk cache toggles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MusicCachePolicySettings {
    /// Cache album/track cover thumbnails.
    pub cover: bool,
    /// Cache downloaded/parsed lyrics.
    pub lyrics: bool,
    /// Cache catalog / provider metadata.
    pub metadata: bool,
    /// Streaming audio cache policy.
    pub streaming_audio: StreamingAudioCachePolicy,
}

impl Default for MusicCachePolicySettings {
    fn default() -> Self {
        Self {
            cover: true,
            lyrics: true,
            metadata: true,
            streaming_audio: StreamingAudioCachePolicy::Provider,
        }
    }
}

/// Naming scheme for downloaded streaming tracks (`provider | artist-title | title-artist | title`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum DownloadNamingMode {
    #[default]
    #[serde(rename = "provider")]
    Provider,
    #[serde(rename = "artist-title")]
    ArtistTitle,
    #[serde(rename = "title-artist")]
    TitleArtist,
    #[serde(rename = "title")]
    Title,
}

impl<'de> Deserialize<'de> for DownloadNamingMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer)?;
        Ok(raw
            .as_deref()
            .map(Self::from_str_id)
            .unwrap_or(Self::Provider))
    }
}

impl DownloadNamingMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::ArtistTitle => "artist-title",
            Self::TitleArtist => "title-artist",
            Self::Title => "title",
        }
    }

    pub fn from_str_id(raw: &str) -> Self {
        match raw.trim() {
            "artist-title" => Self::ArtistTitle,
            "title-artist" => Self::TitleArtist,
            "title" => Self::Title,
            _ => Self::Provider,
        }
    }

    pub fn format_track_name(self, artist: &str, title: &str) -> Option<String> {
        match self {
            Self::Provider => None,
            Self::ArtistTitle => Some(format!("{artist} - {title}")),
            Self::TitleArtist => Some(format!("{title} - {artist}")),
            Self::Title => Some(title.to_string()),
        }
    }
}

/// Download behavior preferences matching Electron `src/shared/downloadPreferences.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DownloadPreferences {
    pub naming: DownloadNamingMode,
    pub embed_metadata: bool,
    pub save_lyrics: bool,
}

/// Sidebar navigation ordering & hidden-page preferences.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationPagePreferences {
    /// Schema version (`1`).
    pub version: u8,
    /// Explicit sidebar order of page IDs.
    pub order: Vec<String>,
    /// Hidden built-in or plugin page IDs.
    pub hidden: Vec<String>,
}

/// Window transparency / frosted glass slider values (`20..=100` / `0..=60`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowTransparencyEffectSettings {
    /// Surface alpha (`20..=100`).
    pub surface_opacity: u32,
    /// Surface backdrop blur (`0..=60`).
    pub surface_blur: u32,
    /// Card alpha (`0..=100`).
    pub card_opacity: u32,
    /// Card blur (`0..=60`).
    pub card_blur: u32,
}

impl Default for WindowTransparencyEffectSettings {
    fn default() -> Self {
        Self {
            surface_opacity: 55,
            surface_blur: 0,
            card_opacity: 60,
            card_blur: 24,
        }
    }
}

/// Startup full-interface experience plugin override (`"完整界面"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupExperienceSelection {
    pub plugin_id: String,
    pub experience_id: String,
}

impl StartupExperienceSelection {
    /// Validates `pluginId` and `experienceId` matching `normalizeStartupExperience`.
    pub fn is_valid(&self) -> bool {
        let p_bytes = self.plugin_id.as_bytes();
        let valid_plugin = !p_bytes.is_empty()
            && p_bytes.len() <= 255
            && p_bytes[0].is_ascii_alphanumeric()
            && p_bytes[1..]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));

        let e_bytes = self.experience_id.as_bytes();
        let valid_exp = !e_bytes.is_empty()
            && e_bytes.len() <= 64
            && e_bytes[0].is_ascii_lowercase()
            && e_bytes[1..]
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');

        valid_plugin && valid_exp
    }
}

/// Default sleep timer user preferences (`defaultMinutes`, `fadeSeconds`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SleepTimerSettings {
    /// Countdown length in minutes (`1..=720`, default `30`).
    pub default_minutes: u32,
    /// Linear volume fade-out window in seconds (`0..=120`, default `10`).
    pub fade_seconds: u32,
}

impl Default for SleepTimerSettings {
    fn default() -> Self {
        Self {
            default_minutes: 30,
            fade_seconds: 10,
        }
    }
}

/// Audio device profile ceiling & stored DAC profiles.
pub use crate::device_profile_settings::ProfileSettings as AudioDeviceProfileSettings;

/// Typed `settings.json` v2 root configuration struct covering every Twilight Echo subsystem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    /// Check signed-in provider state at startup.
    pub auto_check_login: bool,
    /// Legacy alias mirrored from `launch_at_login`.
    pub auto_launch: bool,
    /// Start Twilight Echo automatically on Windows login.
    pub launch_at_login: bool,
    /// Enable GPU / DirectX hardware acceleration.
    pub hardware_acceleration: bool,
    /// Enable global OS-wide media hotkeys.
    pub global_shortcuts: bool,
    /// Per-shortcut disabled overrides (`false` = disabled).
    pub shortcut_enabled: BTreeMap<String, bool>,
    /// Global shortcut accelerator strings.
    pub global_shortcut_bindings: GlobalShortcutSettings,
    /// Legacy tray mirror flag.
    pub minimize_to_tray: bool,
    /// Legacy cache path mirror.
    pub music_cache_path: String,
    /// Primary disk cache root directory.
    pub cache_path: String,
    /// Disk cache retention toggles.
    pub cache_policy: MusicCachePolicySettings,
    /// Automatically analyze BPM on newly imported/played tracks.
    pub auto_analyze_bpm: bool,
    /// Close button action (`quit`, `tray`, `miniPlayer`).
    pub close_window_behavior: CloseWindowBehavior,
    /// Legacy mirror (`close_window_behavior == CloseWindowBehavior::Tray`).
    pub close_to_tray: bool,
    /// Enable Win32 `ITaskbarList3` thumbnail transport buttons.
    pub taskbar_thumbar_buttons_enabled: bool,
    /// Auto-enter Afterglow low-memory mode on minimize/hide.
    pub afterglow_auto_entry: AfterglowAutoEntry,
    /// Unload hidden main UI window automatically in Afterglow/tray.
    pub unload_hidden_main_window: bool,
    /// Whether welcome wizard completed.
    pub onboarding_completed: bool,
    /// Interface generation chosen on the welcome screen or in settings.
    pub frontend_edition: FrontendEdition,
    /// Last welcome screen revision the user confirmed (`0` = never seen).
    pub welcome_revision: u32,
    /// Enables unpacked plugin / developer diagnostics UI.
    pub developer_mode: bool,
    /// Default home tab when opening the app.
    pub startup_home_page: StartupHomePage,
    /// Explicit local vs streaming home routing policy.
    pub home_page_mode: HomePageMode,
    /// Optional startup full-interface experience plugin (`"完整界面"`).
    #[serde(default)]
    pub startup_experience: Option<StartupExperienceSelection>,
    /// Sidebar ordering & visibility preferences.
    pub navigation_pages: NavigationPagePreferences,
    /// Click behavior on track tables (`singleClick` vs `doubleClick`).
    pub track_activation_mode: TrackActivationMode,
    /// Language preference (`system | zh-CN | en-US`).
    pub language: LanguagePreference,
    /// Base theme tone preference (`light | dark | system`).
    #[serde(with="portable_theme_mode")]
    pub theme: ThemeMode,
    /// Active plugin theme ID (`pluginId:themeId`), if a plugin theme is active.
    pub plugin_theme_id: Option<String>,
    /// Active built-in, user, or plugin theme selection (`twilight-theme`).
    pub active_theme: ThemeSelection,
    /// Companion window theme inheritance toggles.
    pub theme_window_inheritance: ThemeWindowInheritance,
    /// Motion / reduced animation setting.
    pub motion_preference: MotionPreference,
    /// Backdrop blur toggle.
    pub blur_effect: bool,
    /// Translucent main window backing.
    pub window_transparency: bool,
    /// Opacity and blur intensity percentages.
    pub window_transparency_effect: WindowTransparencyEffectSettings,
    /// Adaptive accent tint derived from active track cover art.
    pub use_cover_theme: bool,
    /// Scanned local music root folders.
    pub library_folders: Vec<String>,
    /// Folder / path exclusion prefixes skipped during scanning and watching.
    pub library_exclusions: Vec<String>,
    /// Last browsed folder in file picker.
    pub last_library_folder: String,
    /// Download target directory.
    pub download_folder: String,
    /// Download naming & metadata/lyrics sidecar preferences.
    #[serde(default)]
    pub download_preferences: DownloadPreferences,
    /// Genre tag delimiter string.
    pub genre_separators: String,
    /// Automatically watch `library_folders` with `notify`.
    pub watch_library: bool,
    pub music_identification: crate::music_metadata_settings::MusicIdentificationSettings,
    /// Allow fallback queries to LRCLIB online lyrics search.
    pub online_lyrics_fallback: bool,
    /// Windows SMTC (System Media Transport Controls) integration.
    pub smtc_enabled: bool,
    /// Discord Rich Presence IPC integration.
    pub discord_rpc_enabled: bool,
    /// Floating Dynamic Island companion window.
    pub dynamic_island_enabled: bool,
    /// Anonymous telemetry toggle.
    pub telemetry_enabled: bool,
    /// Active accent color name or hex.
    pub accent_color: String,
    /// Light mode accent color.
    pub light_accent_color: String,
    /// Dark mode accent color.
    pub dark_accent_color: String,
    /// UI font family preference (`"system"` or font name).
    pub font_family: String,
    /// Font anti-aliasing preference.
    pub font_rendering: twilight_theme::AppFontRendering,
    /// UI row density.
    pub ui_density: UiDensity,
    /// Full window / per-page background settings (`twilight-theme`).
    pub app_background: AppBackgroundSettings,
    /// Card shadow / blur appearance settings (`twilight-theme`).
    pub card_appearance: CardAppearanceSettings,
    /// Nova edition print language (paper, ink, halftone, type, shape, motion).
    pub nova_look: twilight_theme::NovaLook,
    /// Looks the user saved from the Nova theme editor.
    pub nova_looks: Vec<twilight_theme::NovaLookPreset>,
    /// Per-widget appearance decoration layers (`twilight-theme`).
    pub appearance_layers: AppearanceLayersSettings,
    /// Chrome material (`standard` vs `liquidGlass`).
    pub surface_material: SurfaceMaterial,
    /// Liquid Glass refraction / tint settings (`twilight-theme`).
    pub liquid_glass: LiquidGlassSettings,
    /// Now-playing full-screen background renderer (`fluid | blur | solid`).
    pub now_playing_background: NowPlayingBackground,
    /// GPU fluid flow parameters.
    pub now_playing_fluid: NowPlayingFluidSettings,
    /// Startup playback restore policy.
    pub playback_resume_mode: PlaybackResumeMode,
    /// Previous track button restart-vs-jump threshold policy.
    pub previous_button_action: PreviousButtonAction,
    /// AutoMix AI/transition mode (`off | smart-transition | ai-dj`).
    pub auto_mix_mode: AutoMixMode,
    /// Stem separation quality tier (`"auto"`, `"quality"`, `"fast"`).
    pub auto_mix_stem_mode: String,
    /// Stem separation compute device (`"auto"`, `"cpu"`, `"gpu"`).
    pub auto_mix_stem_device: String,
    /// Demucs stem disk cache cap (MiB).
    #[serde(rename = "autoMixStemCacheMiB", alias = "autoMixStemCacheMib")]
    pub auto_mix_stem_cache_mib: u32,
    /// Sleep timer defaults.
    pub sleep_timer: SleepTimerSettings,
    /// Preferred NetEase playback quality.
    pub ncm_playback_quality: NcmPlaybackQuality,
    /// Report listening history back to NetEase Cloud Music.
    pub ncm_listening_sync_enabled: bool,
    /// Default queue playback mode.
    pub play_mode: PlaybackOrderMode,
    /// Master software gain (`0.0..=1.0`, default `0.7`).
    pub software_volume: f64,
    /// Selected native audio backend (`wasapi`, `asio`, etc.).
    pub audio_output: OutputBackend,
    /// Selected audio device ID (`"auto"` for system default).
    pub audio_device: String,
    /// Exclusive mode toggle (`WASAPI Exclusive` / `ASIO`).
    pub audio_exclusive_mode: bool,
    /// Automatically release exclusive lock when paused/stopped.
    pub audio_exclusive_auto_release: bool,
    /// Pause playback immediately if active output endpoint disconnects.
    pub pause_on_output_disconnect: bool,
    /// Native audio output configuration (`tae`).
    pub audio_output_config: OutputConfig,
    /// Saved device profiles & safety volume ceiling.
    pub audio_device_profiles: AudioDeviceProfileSettings,
    /// Active DSP processing flags, EQ, convolver, crossfeed, and limiter (`tae`).
    pub audio_processing: AudioProcessingSettings,
    #[serde(default, deserialize_with="crate::eq_settings::read_builtin")]
    pub audio_eq_built_in_presets: Option<Vec<crate::eq_settings::EqPreset>>,
    #[serde(default, deserialize_with="crate::eq_settings::read_custom")]
    pub audio_eq_presets: Vec<crate::eq_settings::EqPreset>,
    #[serde(default, deserialize_with="crate::eq_settings::read_auto")]
    pub audio_eq_auto_preamp: Option<crate::eq_settings::AutoPreamp>,
    #[serde(default, deserialize_with="crate::eq_settings::read_headphone")]
    pub headphone_compensation: crate::eq_settings::HeadphoneCompensation,
    /// Last acknowledged native rack, stored atomically with its processing settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsp_rack_graph: Option<tae::types::DspGraphConfig>,
    /// Named DSP scenes (`tae`).
    pub dsp_scenes: Vec<DspScene>,
    /// Currently pinned DSP scene ID.
    pub dsp_pinned_scene_id: Option<String>,
    /// Network proxy routing mode.
    pub proxy_mode: ProxyMode,
    /// Custom proxy hostname/IP.
    pub proxy_host: String,
    /// Custom proxy TCP port.
    pub proxy_port: u16,
    /// Allow fallback to direct connection when proxy fails.
    pub proxy_allow_direct_fallback: bool,
    /// Active streaming provider plugin ID (`"ncm"` default).
    pub streaming_active_provider: String,
    /// Enable LAN Web Remote + HTTP media proxy server.
    pub remote_control_enabled: bool,
    /// Explicit GPUI consent. Old configuration/demo flags alone cannot expose a listener.
    #[serde(default)]
    pub remote_control_native_opt_in: bool,
    /// Permit paired encrypted clients to review and manage plugin packages.
    #[serde(default)]
    pub remote_plugin_management: bool,
    /// Preferred LAN Remote HTTP port (`0` = ephemeral).
    pub remote_control_port: u16,
    /// Optional raw desktop lyrics settings JSON preserved cleanly across versions.
    pub desktop_lyrics: Option<serde_json::Value>,
    /// Optional raw mini-player settings JSON preserved cleanly across versions.
    pub mini_player: Option<serde_json::Value>,
    /// Portable home and playing-page presentation, including each layout's slots.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub player_bar:Option<serde_json::Value>,
    /// Optional raw lyrics appearance settings JSON preserved cleanly.
    pub lyrics_appearance: Option<serde_json::Value>,
    /// User-named lyric profiles and the active profile are separate from the current appearance.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub lyrics_presets:Option<serde_json::Value>,
}

fn graphic_eq_defaults()->Vec<tae::EqBand>{
    [31.,62.,125.,250.,500.,1000.,2000.,4000.,8000.,16000.].into_iter().map(|frequency|tae::EqBand{
        frequency,gain:0.,q:1.,filter_type:"peak".into(),enabled:true,channel_mask:Some(u32::MAX),
    }).collect()
}
impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_check_login: true,
            auto_launch: false,
            launch_at_login: false,
            hardware_acceleration: true,
            global_shortcuts: false,
            shortcut_enabled: BTreeMap::new(),
            global_shortcut_bindings: GlobalShortcutSettings::default(),
            minimize_to_tray: false,
            music_cache_path: String::new(),
            cache_path: String::new(),
            cache_policy: MusicCachePolicySettings::default(),
            auto_analyze_bpm: true,
            close_window_behavior: CloseWindowBehavior::Quit,
            close_to_tray: false,
            taskbar_thumbar_buttons_enabled: true,
            afterglow_auto_entry: AfterglowAutoEntry::Off,
            unload_hidden_main_window: true,
            onboarding_completed: false,
            developer_mode: false,
            startup_home_page: StartupHomePage::Local,
            frontend_edition: FrontendEdition::Nova,
            welcome_revision: 0,
            home_page_mode: HomePageMode::Auto,
            startup_experience: None,
            navigation_pages: NavigationPagePreferences {
                version: 1,
                order: Vec::new(),
                hidden: Vec::new(),
            },
            track_activation_mode: TrackActivationMode::SingleClick,
            language: LanguagePreference::System,
            theme: ThemeMode::System,
            plugin_theme_id: None,
            active_theme: ThemeSelection::default(),
            theme_window_inheritance: ThemeWindowInheritance::default(),
            motion_preference: MotionPreference::System,
            blur_effect: true,
            window_transparency: false,
            window_transparency_effect: WindowTransparencyEffectSettings::default(),
            use_cover_theme: true,
            library_folders: Vec::new(),
            library_exclusions: Vec::new(),
            last_library_folder: String::new(),
            download_folder: String::new(),
            download_preferences: DownloadPreferences::default(),
            genre_separators: twilight_db::identity::DEFAULT_GENRE_SEPARATORS.into(),
            watch_library: true,
            music_identification: Default::default(),
            online_lyrics_fallback: false,
            smtc_enabled: true,
            discord_rpc_enabled: false,
            dynamic_island_enabled: false,
            telemetry_enabled: true,
            accent_color: "blue".to_string(),
            light_accent_color: "blue".to_string(),
            dark_accent_color: "blue".to_string(),
            font_family: "system".to_string(),
            font_rendering: twilight_theme::AppFontRendering::Auto,
            ui_density: UiDensity::Standard,
            app_background: AppBackgroundSettings::default(),
            card_appearance: CardAppearanceSettings::default(),
            nova_look: twilight_theme::NovaLook::default(),
            nova_looks: Vec::new(),
            appearance_layers: default_appearance_layers(),
            surface_material: SurfaceMaterial::Standard,
            liquid_glass: LiquidGlassSettings::default(),
            now_playing_background: NowPlayingBackground::default(),
            now_playing_fluid: NowPlayingFluidSettings::default(),
            playback_resume_mode: PlaybackResumeMode::Off,
            previous_button_action: PreviousButtonAction::Restart,
            auto_mix_mode: AutoMixMode::Off,
            auto_mix_stem_mode: "auto".to_string(),
            auto_mix_stem_device: "auto".to_string(),
            auto_mix_stem_cache_mib: 512,
            sleep_timer: SleepTimerSettings::default(),
            ncm_playback_quality: NcmPlaybackQuality::Auto,
            ncm_listening_sync_enabled: true,
            play_mode: PlaybackOrderMode::Sequential,
            software_volume: DEFAULT_SOFTWARE_VOLUME,
            audio_output: OutputBackend::Wasapi,
            audio_device: "auto".to_string(),
            audio_exclusive_mode: false,
            audio_exclusive_auto_release: false,
            pause_on_output_disconnect: true,
            audio_output_config: OutputConfig::default(),
            audio_device_profiles: AudioDeviceProfileSettings::default(),
            audio_processing: AudioProcessingSettings {
                // The desktop starts with its DSP master off (normalized to direct mode).
                dsp_enabled: false,
                direct_mode: true,
                eq_bands:graphic_eq_defaults(),
                ..AudioProcessingSettings::default()
            },
            audio_eq_built_in_presets: None, audio_eq_presets: Vec::new(),
            audio_eq_auto_preamp: None, headphone_compensation: Default::default(),
            dsp_rack_graph: None,
            dsp_scenes: Vec::new(),
            dsp_pinned_scene_id: None,
            proxy_mode: ProxyMode::Auto,
            proxy_host: String::new(),
            proxy_port: 0,
            proxy_allow_direct_fallback: false,
            streaming_active_provider: "ncm".to_string(),
            remote_control_enabled: false,
            remote_control_native_opt_in: false,
            remote_plugin_management: false,
            remote_control_port: 0,
            desktop_lyrics: None,
            mini_player: None,
            player_bar:None,
            lyrics_appearance: None,
            lyrics_presets:None,
        }
    }
}

impl AppSettings {
    /// Normalizes invariants, compatibility mirrors, paths, and numeric clamps in-place.
    pub fn normalize(&mut self, default_cache_path: &Path) {
        self.auto_mix_stem_cache_mib = normalize_stem_cache_mib(self.auto_mix_stem_cache_mib);
        if self.audio_processing.eq_mode=="graphic" && self.audio_processing.eq_bands.len()<10 {
            let present=self.audio_processing.eq_bands.len();self.audio_processing.eq_bands.extend(graphic_eq_defaults().into_iter().skip(present));
        }
        self.genre_separators =
            twilight_db::identity::normalize_genre_separators(&self.genre_separators);
        self.music_identification.normalize();
        self.auto_launch = self.launch_at_login;
        self.close_to_tray = self.close_window_behavior == CloseWindowBehavior::Tray;

        let chosen_cache = if !self.cache_path.trim().is_empty() {
            self.cache_path.trim().to_string()
        } else if !self.music_cache_path.trim().is_empty() {
            self.music_cache_path.trim().to_string()
        } else {
            default_cache_path.to_string_lossy().into_owned()
        };
        self.cache_path = chosen_cache.clone();
        self.music_cache_path = chosen_cache;

        self.window_transparency_effect.surface_opacity = self
            .window_transparency_effect
            .surface_opacity
            .clamp(20, 100);
        self.window_transparency_effect.surface_blur =
            self.window_transparency_effect.surface_blur.clamp(0, 60);
        self.window_transparency_effect.card_opacity =
            self.window_transparency_effect.card_opacity.clamp(0, 100);
        self.window_transparency_effect.card_blur =
            self.window_transparency_effect.card_blur.clamp(0, 60);

        self.now_playing_fluid.speed = if self.now_playing_fluid.speed.is_finite() {
            ((self.now_playing_fluid.speed.clamp(0.25, 2.5)) * 100.0).round() / 100.0
        } else {
            1.0
        };

        self.sleep_timer.default_minutes = self.sleep_timer.default_minutes.clamp(1, 720);
        self.sleep_timer.fade_seconds = self.sleep_timer.fade_seconds.clamp(0, 120);
        self.audio_processing.dsd_route.normalize();
        crate::playback::normalize_advanced_output(&mut self.audio_output_config);

        self.audio_device_profiles.volume_ceiling =
            if self.audio_device_profiles.volume_ceiling.is_finite() {
                self.audio_device_profiles.volume_ceiling.clamp(0.0, 1.0)
            } else {
                1.0
            };
        let ceiling = self.audio_device_profiles.volume_ceiling;
        self.software_volume = if self.software_volume.is_finite() {
            self.software_volume.clamp(0.0, ceiling)
        } else {
            DEFAULT_SOFTWARE_VOLUME.min(ceiling)
        };

        if tae::is_default_device_alias(&self.audio_device) || self.audio_device.trim().is_empty() {
            self.audio_device = "auto".to_string();
        } else {
            self.audio_device = self.audio_device.trim().to_string();
        }

        // Deduplicate & trim library folders preserving order
        let mut seen = HashSet::new();
        self.library_folders = std::mem::take(&mut self.library_folders)
            .into_iter()
            .map(|p| twilight_db::identity::normalize_portable_library_path(&p))
            .filter(|p| !p.is_empty() && seen.insert(p.to_lowercase()))
            .collect();

        // Deduplicate & trim library exclusions preserving order
        let mut seen_excl = HashSet::new();
        self.library_exclusions = std::mem::take(&mut self.library_exclusions)
            .into_iter()
            .map(|p| twilight_db::identity::normalize_portable_library_path(&p))
            .filter(|p| !p.is_empty() && seen_excl.insert(p.to_lowercase()))
            .collect();

        // Keep plugin_theme_id consistent with active_theme
        self.plugin_theme_id = match &self.active_theme {
            ThemeSelection::Plugin {
                plugin_id,
                theme_id,
            } => Some(format!("{plugin_id}:{theme_id}")),
            _ => None,
        };

        // Normalize all appearance & typography settings
        self.accent_color =
            twilight_theme::normalize_app_accent_color(Some(&self.accent_color), "blue");
        self.light_accent_color =
            twilight_theme::normalize_app_accent_color(Some(&self.light_accent_color), "blue");
        self.dark_accent_color =
            twilight_theme::normalize_app_accent_color(Some(&self.dark_accent_color), "blue");
        self.font_family = twilight_theme::normalize_app_font_family(Some(&self.font_family));
        self.app_background =
            twilight_theme::normalize_app_background_settings(&self.app_background);
        self.card_appearance =
            twilight_theme::normalize_card_appearance_settings(&self.card_appearance);
        self.nova_look.normalize();
        twilight_theme::normalize_nova_look_presets(&mut self.nova_looks);
        self.appearance_layers =
            twilight_theme::normalize_appearance_layers_settings(&self.appearance_layers);
        self.liquid_glass = twilight_theme::clamp_liquid_glass_settings(self.liquid_glass);
        if let Some(ref exp) = self.startup_experience
            && !exp.is_valid()
        {
            self.startup_experience = None;
        }

        // Ensure pinned DSP scene exists
        if let Some(ref pinned) = self.dsp_pinned_scene_id
            && !self.dsp_scenes.iter().any(|s| &s.id == pinned)
        {
            self.dsp_pinned_scene_id = None;
        }

        self.proxy_host = self.proxy_host.trim().chars().take(255).collect();
        if self.streaming_active_provider.trim().is_empty() {
            self.streaming_active_provider = "ncm".to_string();
        } else {
            self.streaming_active_provider = self.streaming_active_provider.trim().to_string();
        }

        self.navigation_pages.version = 1;
        let mut seen_nav = HashSet::new();
        self.navigation_pages
            .order
            .retain(|id| !id.is_empty() && id.len() <= 256 && seen_nav.insert(id.clone()));
        self.navigation_pages.order.truncate(512);
        let mut seen_hid = HashSet::new();
        self.navigation_pages
            .hidden
            .retain(|id| !id.is_empty() && id.len() <= 256 && seen_hid.insert(id.clone()));
        self.navigation_pages.hidden.truncate(512);

        // Keep only explicit `false` overrides in `shortcut_enabled`
        self.shortcut_enabled.retain(|_, &mut enabled| !enabled);
    }
}

/// Thread-safe persistent repository for `settings.json` with atomic write & `.bak` recovery.
pub struct SettingsStore {
    file_path: PathBuf,
    default_cache_path: PathBuf,
    writer: Mutex<()>,
    current: RwLock<Arc<AppSettings>>,
    system_locale_hint: RwLock<Option<String>>,
    metadata_changes: tokio::sync::watch::Sender<()>,
    backup_revision:std::sync::atomic::AtomicU64,
    pub(crate) backup_paths:parking_lot::Mutex<crate::settings_backup::PathGrants>,
}

/// Canonical cache choices from twilightAutoMix.ts. Zero disables the stem cache.
pub(crate) fn normalize_stem_cache_mib(mib:u32)->u32 {
    match mib {0|256|1024|2048=>mib,_=>512}
}

impl SettingsStore {
    const JSON_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "settings.json",
        max_bytes: MAX_SETTINGS_FILE_BYTES,
    };

    /// Loads `settings.json` (recovering via `.bak` on corruption), normalizes defaults,
    /// and returns a live [`SettingsStore`].
    pub fn load_or_default(
        file_path: impl AsRef<Path>,
        default_cache_path: impl AsRef<Path>,
    ) -> CoreResult<Self> {
        let file_path = file_path.as_ref().to_path_buf();
        let default_cache_path = default_cache_path.as_ref().to_path_buf();
        let mut settings =
            match load_json_file_with_backup::<AppSettings, _>(&file_path, Self::JSON_OPTS, |_| {
                true
            })? {
                JsonFileLoadResult::Missing => AppSettings::default(),
                JsonFileLoadResult::Loaded(s) => s,
                JsonFileLoadResult::Recovered { value, .. } => value,
            };
        settings.normalize(&default_cache_path);
        Ok(Self {
            file_path,
            default_cache_path,
            writer: Mutex::new(()),
            current: RwLock::new(Arc::new(settings)),
            system_locale_hint: RwLock::new(None),
            metadata_changes: tokio::sync::watch::channel(()).0,
            backup_revision:Default::default(),
            backup_paths:Default::default(),
        })
    }

    /// Creates an in-memory/unbacked store using `default_cache_path` (persisting to `file_path`
    /// when [`Self::save`] / [`Self::update`] runs).
    pub fn new_default(file_path: impl AsRef<Path>, default_cache_path: impl AsRef<Path>) -> Self {
        let default_cache_path = default_cache_path.as_ref().to_path_buf();
        let mut settings = AppSettings::default();
        settings.normalize(&default_cache_path);
        Self {
            file_path: file_path.as_ref().to_path_buf(),
            default_cache_path,
            writer: Mutex::new(()),
            current: RwLock::new(Arc::new(settings)),
            system_locale_hint: RwLock::new(None),
            metadata_changes: tokio::sync::watch::channel(()).0,
            backup_revision:Default::default(),
            backup_paths:Default::default(),
        }
    }

    /// Sets host OS BCP-47 locale string used when `settings.language == LanguagePreference::System`.
    pub fn set_system_locale_hint(&self, locale: Option<String>) {
        *self.system_locale_hint.write() = locale;
    }

    /// Resolves effective UI locale from `settings.language` + system locale hint (`zh-CN` fallback).
    pub fn resolved_locale(&self) -> AppLocale {
        let lang = self.current.read().language;
        let hint = self.system_locale_hint.read();
        resolve_locale(lang, hint.as_deref(), AppLocale::ZhCn)
    }

    pub fn hifi_preferences(&self) -> (SleepTimerSettings, bool) {
        let s = self.current.read();
        (s.sleep_timer, s.use_cover_theme)
    }

    pub fn cover_cache_root(&self)->Option<std::path::PathBuf>{let s=self.current.read();s.cache_policy.cover.then(||std::path::Path::new(&s.cache_path).join("cover-cache"))}
    /// Returns an owned snapshot of current normalized settings.
    pub fn snapshot(&self) -> AppSettings {
        self.shared_snapshot().as_ref().clone()
    }

    /// Shares the latest committed settings with readers that do not need a mutable copy.
    pub fn shared_snapshot(&self) -> Arc<AppSettings> {
        self.current.read().clone()
    }

    pub(crate) fn subscribe_metadata(&self) -> tokio::sync::watch::Receiver<()> {
        self.metadata_changes.subscribe()
    }

    /// Applies an in-place mutation closure, re-normalizes, and atomically writes `settings.json`.
    pub fn update<F>(&self, mutate: F) -> CoreResult<AppSettings>
    where
        F: FnOnce(&mut AppSettings),
    {
        self.try_update(|s|{mutate(s);Ok(())})
    }
    pub fn try_update<F>(&self, mutate: F) -> CoreResult<AppSettings>
    where
        F: FnOnce(&mut AppSettings) -> CoreResult<()>,
    {
        let _writer = self.writer.lock();
        let previous = self.shared_snapshot();
        let mut next = previous.as_ref().clone();
        mutate(&mut next)?;
        next.normalize(&self.default_cache_path);
        write_json_value_atomic(&self.file_path, &next, Self::JSON_OPTS, |_| true)?;
        self.publish(&previous, &next);
        Ok(next)
    }

    // The writer mutex serializes transactions. Readers see the last committed
    // settings throughout validation, persistence and rollback.
    fn publish(&self, previous: &AppSettings, next: &AppSettings) {
        let changed = previous.music_identification != next.music_identification
            || previous.language != next.language;
        self.backup_paths.lock().remember_removed(previous, next);
        let published = Arc::new(next.clone());
        {
            let mut current = self.current.write();
            *current = published;
            self.backup_revision.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        if changed {
            self.metadata_changes.send_replace(());
        }
    }

    pub(crate) fn default_cache_for_backup(&self)->&Path{&self.default_cache_path}
    pub(crate) fn backup_snapshot(&self)->(AppSettings,u64){let v=self.current.read();(v.as_ref().clone(),self.backup_revision.load(std::sync::atomic::Ordering::Acquire))}
    pub(crate) fn commit_settings_pair(
        &self,
        revision: u64,
        old: &AppSettings,
        next: AppSettings,
        preflight: impl FnOnce() -> CoreResult<()>,
        after: impl FnOnce() -> CoreResult<()>,
        effects: impl Fn(&AppSettings, &AppSettings) -> CoreResult<()>,
    ) -> CoreResult<AppSettings> {
        let _writer = self.writer.lock();
        let locale = self.resolved_locale();
        if self.backup_revision.load(std::sync::atomic::Ordering::Acquire) != revision
            || self.current.read().as_ref() != old
        {
            return Err(crate::CoreError::Conflict(pick(
                locale,
                "设置已变化，请重新选择备份",
                "Settings changed, please reselect the backup",
            ).into()));
        }
        preflight()?;
        let mut wrote_settings = false;
        let result = (|| -> CoreResult<()> {
            effects(old, &next)?;
            write_json_value_atomic(&self.file_path, &next, Self::JSON_OPTS, |_| true)?;
            wrote_settings = true;
            after()
        })();
        if let Err(error) = result {
            let restore = effects(&next, old);
            if wrote_settings {
                write_json_value_atomic(&self.file_path, old, Self::JSON_OPTS, |_| true)?;
            }
            if let Err(rollback) = restore {
                return Err(crate::CoreError::Conflict(match locale {
                    AppLocale::ZhCn => format!("设置恢复失败：{error}；恢复先前的状态失败：{rollback}"),
                    AppLocale::EnUs => format!("Failed to restore settings: {error}; failed to roll back prior state: {rollback}"),
                }));
            }
            return Err(error);
        }
        self.publish(old, &next);
        Ok(next)
    }
    /// Persists the current in-memory snapshot atomically to `settings.json`.
    pub fn save(&self) -> CoreResult<()> {
        let _writer = self.writer.lock();
        let snap = self.snapshot();
        write_json_value_atomic(&self.file_path, &snap, Self::JSON_OPTS, |_| true)?;
        Ok(())
    }

    /// Merges raw JSON fields imported from legacy `app_kv_domains["settings"]`.
    pub fn import_legacy_json(&self, raw_json: &str) -> CoreResult<AppSettings> {
        let partial: AppSettings = serde_json::from_str(raw_json)?;
        self.update(|s| *s = partial)
    }

    /// Exports the current normalized settings snapshot as formatted JSON.
    pub fn export_json(&self) -> CoreResult<String> {
        let snap = self.snapshot();
        Ok(format!("{}\n", serde_json::to_string_pretty(&snap)?))
    }

    /// Returns the path of `settings.json`.
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }
}

/// Resettable settings groups matching Electron `BackupAndResetSettingsSection.vue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsResetGroup {
    Appearance,
    Playback,
    Lyrics,
    DesktopLyrics,
}

impl SettingsResetGroup {
    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw {
            "appearance" => Some(Self::Appearance),
            "playback" => Some(Self::Playback),
            "lyrics" => Some(Self::Lyrics),
            "desktopLyrics" => Some(Self::DesktopLyrics),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        self.label_for(AppLocale::ZhCn)
    }

    pub fn label_for(self, locale: AppLocale) -> &'static str {
        match self {
            Self::Appearance => pick(locale, "外观与播放条", "Appearance & Player Bar"),
            Self::Playback => pick(locale, "播放与音效", "Playback & Audio"),
            Self::Lyrics => pick(locale, "播放页歌词", "Now Playing Lyrics"),
            Self::DesktopLyrics => pick(locale, "桌面歌词", "Desktop Lyrics"),
        }
    }
}

impl AppSettings {
    /// Resets only the fields belonging to `group` back to defaults without touching library
    /// folders, plugins, or unrelated user preferences.
    pub fn reset_group(&mut self, group: SettingsResetGroup) {
        let group = match group {SettingsResetGroup::Appearance=>"appearance",SettingsResetGroup::Playback=>"playback",SettingsResetGroup::Lyrics=>"lyrics",SettingsResetGroup::DesktopLyrics=>"desktopLyrics"};
        static PATCHES:std::sync::LazyLock<serde_json::Value>=std::sync::LazyLock::new(||serde_json::from_str(include_str!("../assets/settings-group-defaults.json")).expect("source reset actions produce JSON"));
        let mut current=serde_json::to_value(&*self).expect("serializable settings");for(key,value)in PATCHES[group].as_object().expect("known source reset group"){
            // Both are partial surface/processing updates on the original page; device- and DSP-specific fields are retained.
            if matches!(key.as_str(),"audioProcessing"|"audioOutputConfig"){current[key].as_object_mut().expect("typed settings object").extend(value.as_object().expect("source setting patch").clone())}else{current[key]=value.clone()}
        }
        *self=serde_json::from_value(current).expect("validated source defaults");

    }
}

mod portable_theme_mode{
 use super::*;use serde::{Serializer,Deserializer};
 pub fn serialize<S:Serializer>(v:&ThemeMode,s:S)->Result<S::Ok,S::Error>{s.serialize_str(match v{ThemeMode::Light=>"pureWhite",ThemeMode::Dark=>"dark",ThemeMode::System=>"system"})}
 pub fn deserialize<'de,D:Deserializer<'de>>(d:D)->Result<ThemeMode,D::Error>{match String::deserialize(d)?.as_str(){"pureWhite"|"light"=>Ok(ThemeMode::Light),"dark"=>Ok(ThemeMode::Dark),"system"=>Ok(ThemeMode::System),v=>Err(serde::de::Error::unknown_variant(v,&["pureWhite","dark","system"]))}}
}

#[cfg(test)]
mod appearance_settings_tests {
    use super::*;
    use twilight_theme::{AppBackgroundPage, LiquidGlassCoverage};

    #[test]
    fn settings_readers_keep_the_committed_value_during_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new_default(dir.path().join("settings.json"), dir.path());
        let previous = store.shared_snapshot();
        let old_volume = previous.software_volume;
        assert!(Arc::ptr_eq(&previous, &store.shared_snapshot()));
        store.update(|settings| {
            settings.software_volume = 0.42;
            let visible = store.current.try_read().expect("a writer blocked snapshot readers");
            assert_eq!(visible.software_volume, old_volume);
        }).unwrap();
        assert_eq!(store.snapshot().software_volume, 0.42);
        assert_eq!(store.shared_snapshot().software_volume, 0.42);
        assert_eq!(previous.software_volume, old_volume);
    }

    #[test]
    fn normalize_clamps_appearance_fields_and_validates_startup_experience() {
        let mut s = AppSettings::default();
        s.accent_color = "invalid!".into();
        s.light_accent_color = "#12ABEF".into();
        s.dark_accent_color = "rose".into();
        s.font_family = "local:bad;font".into();
        s.liquid_glass.coverage = LiquidGlassCoverage::Expanded;
        s.liquid_glass.home_cards.enabled = true;
        s.liquid_glass.dark.blur_amount = 999.0;
        s.card_appearance.light.border_width = 50.0;
        s.app_background.global.light = "not-hex".into();
        s.startup_experience = Some(StartupExperienceSelection {
            plugin_id: "../bad".into(),
            experience_id: "main".into(),
        });

        s.normalize(Path::new("C:/cache"));

        assert_eq!(s.accent_color, "blue");
        assert_eq!(s.light_accent_color, "#12abef");
        assert_eq!(s.dark_accent_color, "rose");
        assert_eq!(s.font_family, "system");
        assert_eq!(s.liquid_glass.coverage, LiquidGlassCoverage::Functional);
        assert!(!s.liquid_glass.home_cards.enabled);
        assert_eq!(s.liquid_glass.dark.blur_amount, 40.0);
        assert_eq!(s.card_appearance.light.border_width, 3.0);
        assert_eq!(s.app_background.global.light, "#f4f4f7");
        assert_eq!(s.app_background.pages.len(), 4);
        assert!(s.app_background.pages[&AppBackgroundPage::Local].inherit);
        assert!(s.startup_experience.is_none());
    }

    #[test]
    fn startup_experience_persists_across_settings_store_reload() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("settings.json");
        let cache = dir.path().join("cache");
        let store = SettingsStore::new_default(&file, &cache);
        store
            .update(|s| {
                s.startup_experience = Some(StartupExperienceSelection {
                    plugin_id: "com.twilight.rhine-archive".into(),
                    experience_id: "rhine-lab".into(),
                });
                s.font_family = "local:  LXGW WenKai ".into();
                s.font_rendering = twilight_theme::AppFontRendering::Crisp;
                s.ui_density = UiDensity::Compact;
            })
            .expect("save settings");

        let reloaded = SettingsStore::load_or_default(&file, &cache).expect("reload settings");
        let snap = reloaded.snapshot();
        assert_eq!(
            snap.startup_experience,
            Some(StartupExperienceSelection {
                plugin_id: "com.twilight.rhine-archive".into(),
                experience_id: "rhine-lab".into(),
            })
        );
        assert_eq!(snap.font_family, "local:LXGW WenKai");
        assert_eq!(snap.font_rendering, twilight_theme::AppFontRendering::Crisp);
        assert_eq!(snap.ui_density, UiDensity::Compact);
    }

    #[test]
    fn download_preferences_default_and_camelcase_roundtrip() {
        // Legacy settings.json without downloadPreferences deserializes cleanly to Electron defaults.
        let legacy: AppSettings = serde_json::from_str(r#"{"downloadFolder":"D:\\Music"}"#)
            .expect("legacy settings deserialize");
        assert_eq!(legacy.download_folder, r"D:\Music");
        assert_eq!(legacy.download_preferences.naming, DownloadNamingMode::Provider);
        assert!(!legacy.download_preferences.embed_metadata);
        assert!(!legacy.download_preferences.save_lyrics);
        assert_eq!(
            legacy.download_preferences.naming.format_track_name("歌手", "歌曲名"),
            None
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("settings.json");
        let cache = dir.path().join("cache");
        let store = SettingsStore::new_default(&file, &cache);
        store
            .update(|s| {
                s.download_preferences = DownloadPreferences {
                    naming: DownloadNamingMode::ArtistTitle,
                    embed_metadata: true,
                    save_lyrics: true,
                };
            })
            .expect("save download preferences");

        let raw_json = std::fs::read_to_string(&file).expect("read settings.json");
        let parsed: serde_json::Value = serde_json::from_str(&raw_json).expect("json value");
        assert_eq!(parsed["downloadPreferences"]["naming"], "artist-title");
        assert_eq!(parsed["downloadPreferences"]["embedMetadata"], true);
        assert_eq!(parsed["downloadPreferences"]["saveLyrics"], true);

        let reloaded = SettingsStore::load_or_default(&file, &cache).expect("reload");
        assert_eq!(
            reloaded.snapshot().download_preferences,
            DownloadPreferences {
                naming: DownloadNamingMode::ArtistTitle,
                embed_metadata: true,
                save_lyrics: true,
            }
        );
        assert_eq!(
            DownloadNamingMode::TitleArtist.format_track_name("歌手", "歌曲名"),
            Some("歌曲名 - 歌手".to_string())
        );
        assert_eq!(
            DownloadNamingMode::Title.format_track_name("歌手", "歌曲名"),
            Some("歌曲名".to_string())
        );
    }

    #[test]
    fn download_naming_mode_unknown_string_falls_back_to_provider() {
        let unknown: DownloadNamingMode =
            serde_json::from_str(r#""unexpected-mode""#).expect("unknown naming fallback");
        assert_eq!(unknown, DownloadNamingMode::Provider);

        let null_mode: DownloadNamingMode =
            serde_json::from_str("null").expect("null naming fallback");
        assert_eq!(null_mode, DownloadNamingMode::Provider);

        let settings: AppSettings = serde_json::from_str(
            r#"{"downloadPreferences":{"naming":"legacy-custom","embedMetadata":true,"saveLyrics":true}}"#,
        )
        .expect("app settings with unknown naming deserializes");
        assert_eq!(settings.download_preferences.naming, DownloadNamingMode::Provider);
        assert!(settings.download_preferences.embed_metadata);
        assert!(settings.download_preferences.save_lyrics);
    }

    #[test]
    fn reset_group_only_resets_selected_group_and_export_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("settings.json");
        let cache = dir.path().join("cache");
        let store = SettingsStore::new_default(&file, &cache);
        store
            .update(|s| {
                s.library_folders = vec![r"D:\Music".into()];
                s.developer_mode = true;
                s.theme = ThemeMode::Dark;
                s.light_accent_color = "rose".into();
                s.software_volume = 0.25;
                s.audio_exclusive_mode = true;
                s.online_lyrics_fallback = true;
                s.lyrics_appearance = Some(serde_json::json!({"fontSize": 32}));
                s.desktop_lyrics = Some(serde_json::json!({"enabled": true}));
            })
            .expect("update settings");

        let exported = store.export_json().expect("export json");

        store
            .update(|s| s.reset_group(SettingsResetGroup::Appearance))
            .expect("reset appearance");
        let after_app = store.snapshot();
        assert_eq!(after_app.theme, ThemeMode::System);
        assert_eq!(after_app.light_accent_color, "rose");
        assert_eq!(after_app.library_folders, vec!["d:/Music".to_string()]);
        assert!(after_app.developer_mode);
        assert!(after_app.audio_exclusive_mode);
        assert!(after_app.online_lyrics_fallback);
        assert!(after_app.desktop_lyrics.is_some());

        store
            .update(|s| s.reset_group(SettingsResetGroup::Playback))
            .expect("reset playback");
        let after_pb = store.snapshot();
        assert!(!after_pb.audio_exclusive_mode);
        assert!((after_pb.software_volume - 0.25).abs() < 1e-6);
        assert!(after_pb.online_lyrics_fallback);

        store
            .update(|s| s.reset_group(SettingsResetGroup::Lyrics))
            .expect("reset lyrics");
        let after_lyr = store.snapshot();
        assert!(after_lyr.online_lyrics_fallback);
        assert_eq!(after_lyr.lyrics_appearance.as_ref().unwrap()["fontSize"],serde_json::json!(30));
        assert!(after_lyr.desktop_lyrics.is_some());

        store
            .update(|s| s.reset_group(SettingsResetGroup::DesktopLyrics))
            .expect("reset desktopLyrics");
        assert_eq!(store.snapshot().desktop_lyrics.as_ref().unwrap()["enabled"],false);

        // Importing the exported JSON restores the pre-reset state.
        let imported = store.import_legacy_json(&exported).expect("import json");
        assert_eq!(imported.theme, ThemeMode::Dark);
        assert!(imported.audio_exclusive_mode);
        assert!(imported.desktop_lyrics.is_some());
    }

    #[test]
    fn telemetry_enabled_persists_and_defaults_to_true() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("settings.json");
        let cache = dir.path().join("cache");
        let store = SettingsStore::new_default(&file, &cache);
        assert!(store.snapshot().telemetry_enabled);

        store.update(|s| s.telemetry_enabled = false).expect("disable telemetry");
        let raw = std::fs::read_to_string(&file).expect("read settings.json");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(parsed["telemetryEnabled"], serde_json::json!(false));

        let reloaded = SettingsStore::load_or_default(&file, &cache).expect("reload");
        assert!(!reloaded.snapshot().telemetry_enabled);
    }
}
