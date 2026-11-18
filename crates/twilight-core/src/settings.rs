//! Typed `AppSettings` v2 configuration store, defaults, validation/clamping rules,
//! and atomic `.tmp/.bak/.corrupt` persistence backed by `twilight_media::atomic_json`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tae::dsp::DspScene;
use tae::router::AudioDeviceProfile;
use tae::types::{AudioProcessingSettings, AutoMixMode, OutputBackend, OutputConfig};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_theme::{
    AppBackgroundSettings, AppearanceLayersSettings, CardAppearanceSettings, LiquidGlassSettings,
    SurfaceMaterial, ThemeMode, ThemeSelection, ThemeWindowInheritance, default_appearance_layers,
};

use crate::error::CoreResult;
use crate::i18n::LanguagePreference;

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
    #[default]
    Fluid,
    /// Static blurred cover backdrop.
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioDeviceProfileSettings {
    /// Maximum allowed software volume ceiling (`0.0..=1.0`, default `1.0`).
    pub volume_ceiling: f64,
    /// Saved device-specific audio output / DSP profiles.
    pub profiles: Vec<AudioDeviceProfile>,
}

impl Default for AudioDeviceProfileSettings {
    fn default() -> Self {
        Self {
            volume_ceiling: 1.0,
            profiles: Vec::new(),
        }
    }
}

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
    /// Enables unpacked plugin / developer diagnostics UI.
    pub developer_mode: bool,
    /// Default home tab when opening the app.
    pub startup_home_page: StartupHomePage,
    /// Explicit local vs streaming home routing policy.
    pub home_page_mode: HomePageMode,
    /// Sidebar ordering & visibility preferences.
    pub navigation_pages: NavigationPagePreferences,
    /// Click behavior on track tables (`singleClick` vs `doubleClick`).
    pub track_activation_mode: TrackActivationMode,
    /// Language preference (`system | zh-CN | en-US`).
    pub language: LanguagePreference,
    /// Base theme tone preference (`light | dark | system`).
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
    /// Genre tag delimiter string.
    pub genre_separators: String,
    /// Automatically watch `library_folders` with `notify`.
    pub watch_library: bool,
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
    /// Preferred LAN Remote HTTP port (`0` = ephemeral).
    pub remote_control_port: u16,
    /// Optional raw desktop lyrics settings JSON preserved cleanly across versions.
    pub desktop_lyrics: Option<serde_json::Value>,
    /// Optional raw mini-player settings JSON preserved cleanly across versions.
    pub mini_player: Option<serde_json::Value>,
    /// Optional raw lyrics appearance settings JSON preserved cleanly.
    pub lyrics_appearance: Option<serde_json::Value>,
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
            home_page_mode: HomePageMode::Auto,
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
            genre_separators: ",;/|、；".to_string(),
            watch_library: true,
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
            appearance_layers: default_appearance_layers(),
            surface_material: SurfaceMaterial::Standard,
            liquid_glass: LiquidGlassSettings::default(),
            now_playing_background: NowPlayingBackground::Fluid,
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
            audio_processing: AudioProcessingSettings::default(),
            dsp_scenes: Vec::new(),
            dsp_pinned_scene_id: None,
            proxy_mode: ProxyMode::Auto,
            proxy_host: String::new(),
            proxy_port: 0,
            proxy_allow_direct_fallback: false,
            streaming_active_provider: "ncm".to_string(),
            remote_control_enabled: false,
            remote_control_port: 0,
            desktop_lyrics: None,
            mini_player: None,
            lyrics_appearance: None,
        }
    }
}

impl AppSettings {
    /// Normalizes invariants, compatibility mirrors, paths, and numeric clamps in-place.
    pub fn normalize(&mut self, default_cache_path: &Path) {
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

        self.audio_device_profiles.volume_ceiling =
            if self.audio_device_profiles.volume_ceiling.is_finite() {
                self.audio_device_profiles.volume_ceiling.clamp(0.05, 1.0)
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
    current: RwLock<AppSettings>,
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
            current: RwLock::new(settings),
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
            current: RwLock::new(settings),
        }
    }

    /// Returns a cloned snapshot of current normalized settings.
    pub fn snapshot(&self) -> AppSettings {
        self.current.read().clone()
    }

    /// Applies an in-place mutation closure, re-normalizes, and atomically writes `settings.json`.
    pub fn update<F>(&self, mutate: F) -> CoreResult<AppSettings>
    where
        F: FnOnce(&mut AppSettings),
    {
        let next = {
            let mut guard = self.current.write();
            mutate(&mut guard);
            guard.normalize(&self.default_cache_path);
            guard.clone()
        };
        write_json_value_atomic(&self.file_path, &next, Self::JSON_OPTS, |_| true)?;
        Ok(next)
    }

    /// Persists the current in-memory snapshot atomically to `settings.json`.
    pub fn save(&self) -> CoreResult<()> {
        let snap = self.snapshot();
        write_json_value_atomic(&self.file_path, &snap, Self::JSON_OPTS, |_| true)?;
        Ok(())
    }

    /// Merges raw JSON fields imported from legacy `app_kv_domains["settings"]`.
    pub fn import_legacy_json(&self, raw_json: &str) -> CoreResult<AppSettings> {
        let partial: AppSettings = serde_json::from_str(raw_json)?;
        self.update(|s| *s = partial)
    }

    /// Returns the path of `settings.json`.
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }
}
