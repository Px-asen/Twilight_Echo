//! Shared state snapshots, playback commands, WCAG contrast utilities, Rhine Experience
//! temporary window theme overrides, and Win32 HWND helpers for secondary GPUI windows.

use gpui::prelude::{FluentBuilder, StatefulInteractiveElement};
use gpui::{
    App, AppContext as _, Bounds, BoxShadow, DispatchPhase, ElementId, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, RenderOnce, SharedString, Size, Styled as _,
    Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div,
    point, px, size,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use twilight_model::{AppLocale, PlaybackOrderMode};
use twilight_theme::{
    ThemeIconSlot, ThemeRgbColor, mix_theme_colors, parse_theme_rgb, theme_contrast_ratio,
    theme_relative_luminance, theme_rgb_to_hex,
};
use twilight_ui::{ActiveLocaleState, UiLocale, hsla_from_rgb_u8, l, parse_css_color};

#[cfg(target_os = "windows")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(not(target_os = "windows"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::HWND;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, WS_EX_TOOLWINDOW,
};

/// Maximum valid playback timeline duration accepted from external state pushes (7 days).
pub const MAX_PLAYBACK_SECONDS: f64 = 60.0 * 60.0 * 24.0 * 7.0;

/// Maximum queue length tracked in companion window snapshots.
pub const MAX_QUEUE_LENGTH: usize = 100_000;

/// Maximum sample rate accepted in track format snapshots.
pub const MAX_SAMPLE_RATE_HZ: u32 = 768_000;

/// Default dominant fallback accent (`#8fa8b5`).
pub const DEFAULT_DOMINANT_COLOR: &str = "#8fa8b5";

/// Shared companion-window play mode matching `shared/miniPlayer.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MiniPlayerPlayMode {
    #[default]
    Sequential,
    ListLoop,
    Repeat,
    Shuffle,
    Heart,
}

impl From<PlaybackOrderMode> for MiniPlayerPlayMode {
    fn from(mode: PlaybackOrderMode) -> Self {
        match mode {
            PlaybackOrderMode::Sequential => Self::Sequential,
            PlaybackOrderMode::ListLoop => Self::ListLoop,
            PlaybackOrderMode::Repeat => Self::Repeat,
            PlaybackOrderMode::Shuffle => Self::Shuffle,
            PlaybackOrderMode::Heart => Self::Heart,
        }
    }
}

impl From<MiniPlayerPlayMode> for PlaybackOrderMode {
    fn from(mode: MiniPlayerPlayMode) -> Self {
        match mode {
            MiniPlayerPlayMode::Sequential => Self::Sequential,
            MiniPlayerPlayMode::ListLoop => Self::ListLoop,
            MiniPlayerPlayMode::Repeat => Self::Repeat,
            MiniPlayerPlayMode::Shuffle => Self::Shuffle,
            MiniPlayerPlayMode::Heart => Self::Heart,
        }
    }
}

impl MiniPlayerPlayMode {
    /// Localized Chinese label matching `MiniPlayerApp.vue`.
    pub const fn label(self) -> &'static str {
        self.localized_label(AppLocale::ZhCn)
    }

    /// Localized playback mode label for the requested locale.
    pub const fn localized_label(self, locale: AppLocale) -> &'static str {
        match (self, locale) {
            (Self::Sequential, AppLocale::ZhCn) => "顺序播放",
            (Self::Sequential, AppLocale::EnUs) => "Sequential",
            (Self::ListLoop, AppLocale::ZhCn) => "列表循环",
            (Self::ListLoop, AppLocale::EnUs) => "Repeat All",
            (Self::Repeat, AppLocale::ZhCn) => "单曲循环",
            (Self::Repeat, AppLocale::EnUs) => "Repeat One",
            (Self::Shuffle, AppLocale::ZhCn) => "随机播放",
            (Self::Shuffle, AppLocale::EnUs) => "Shuffle",
            (Self::Heart, AppLocale::ZhCn) => "心动模式",
            (Self::Heart, AppLocale::EnUs) => "Heart Mode",
        }
    }

    /// Icon slot matching `PlaybackModeIcon` / `twilight-theme`.
    pub const fn icon_slot(self) -> ThemeIconSlot {
        match self {
            Self::Sequential => ThemeIconSlot::PlaybackSequential,
            Self::ListLoop => ThemeIconSlot::PlaybackListLoop,
            Self::Repeat => ThemeIconSlot::PlaybackRepeat,
            Self::Shuffle => ThemeIconSlot::PlaybackShuffle,
            Self::Heart => ThemeIconSlot::PlaybackHeart,
        }
    }
}

/// Converts [`AppLocale`] into the UI-layer [`UiLocale`].
pub const fn ui_locale_from_app(locale: AppLocale) -> UiLocale {
    match locale {
        AppLocale::ZhCn => UiLocale::ZhCn,
        AppLocale::EnUs => UiLocale::EnUs,
    }
}

/// Converts [`UiLocale`] into [`AppLocale`].
pub const fn app_locale_from_ui(locale: UiLocale) -> AppLocale {
    match locale {
        UiLocale::ZhCn => AppLocale::ZhCn,
        UiLocale::EnUs => AppLocale::EnUs,
    }
}

/// Resolves the active companion-window locale, preferring GPUI [`ActiveLocaleState`] when set.
pub(crate) fn resolve_window_locale(cx: &App, snapshot_locale: AppLocale) -> UiLocale {
    cx.try_global::<ActiveLocaleState>()
        .map(|s| s.0)
        .unwrap_or_else(|| ui_locale_from_app(snapshot_locale))
}

/// Companion-window track metadata snapshot shared by Mini Player and Dynamic Island.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerTrackSnapshot {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub track_number: u32,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub bit_depth: Option<u8>,
    #[serde(default)]
    pub cover_source: Option<String>,
}

/// Derived audio quality badge for companion UI display (`Hi-Res` vs `Lossless`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackQualitySummary {
    pub label: String,
    pub spec: String,
    pub is_hi_res: bool,
}

impl MiniPlayerTrackSnapshot {
    /// Derives `Hi-Res` / `Lossless` badge and spec string matching `MiniPlayerApp.vue`.
    pub fn quality_summary(&self) -> TrackQualitySummary {
        let format = self
            .format
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_ascii_uppercase();
        let sample_rate = match self.sample_rate {
            Some(rate) if rate >= 1000 => {
                if rate.is_multiple_of(1000) {
                    format!("{}kHz", rate / 1000)
                } else {
                    format!("{:.1}kHz", f64::from(rate) / 1000.0)
                }
            }
            Some(rate) if rate > 0 => format!("{rate}Hz"),
            _ => String::new(),
        };
        let bit_depth = match self.bit_depth {
            Some(depth) if depth > 0 => format!("{depth}bit"),
            _ => String::new(),
        };
        let parts: Vec<&str> = [format.as_str(), bit_depth.as_str(), sample_rate.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        let spec = parts.join(" · ");
        let lossless = matches!(
            format.as_str(),
            "FLAC" | "ALAC" | "WAV" | "AIFF" | "AIF" | "APE" | "DSF" | "DFF" | "TTA" | "WV" | "M4A"
        );
        let is_hi_res =
            self.bit_depth.unwrap_or(0) >= 24 || self.sample_rate.unwrap_or(0) >= 96_000;
        let label = if is_hi_res {
            "Hi-Res".to_string()
        } else if lossless {
            "Lossless".to_string()
        } else {
            String::new()
        };
        TrackQualitySummary {
            label,
            spec,
            is_hi_res,
        }
    }
}

/// Shared playback state snapshot pushed from `AppCore` to companion windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerStateSnapshot {
    #[serde(default)]
    pub captured_at_ms: Option<u64>,
    #[serde(default)]
    pub track: Option<MiniPlayerTrackSnapshot>,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub is_loading: bool,
    #[serde(default)]
    pub is_live: bool,
    #[serde(default)]
    pub current_time: f64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default = "default_playback_rate")]
    pub playback_rate: f64,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default)]
    pub play_mode: MiniPlayerPlayMode,
    #[serde(default)]
    pub favorite_available: bool,
    #[serde(default)]
    pub favorite_liked: bool,
    #[serde(default)]
    pub favorite_loading: bool,
    #[serde(default = "default_dominant_color")]
    pub dominant_color: String,
    #[serde(default = "default_queue_index")]
    pub queue_index: isize,
    #[serde(default)]
    pub queue_length: usize,
    #[serde(default)]
    pub locale: AppLocale,
}

const fn default_playback_rate() -> f64 {
    1.0
}

const fn default_volume() -> f64 {
    0.7
}

fn default_dominant_color() -> String {
    DEFAULT_DOMINANT_COLOR.to_string()
}

const fn default_queue_index() -> isize {
    -1
}

impl Default for MiniPlayerStateSnapshot {
    fn default() -> Self {
        Self {
            captured_at_ms: None,
            track: None,
            is_playing: false,
            is_loading: false,
            is_live: false,
            current_time: 0.0,
            duration: 0.0,
            playback_rate: 1.0,
            volume: 0.7,
            play_mode: MiniPlayerPlayMode::Sequential,
            favorite_available: false,
            favorite_liked: false,
            favorite_loading: false,
            dominant_color: DEFAULT_DOMINANT_COLOR.to_string(),
            queue_index: -1,
            queue_length: 0,
            locale: AppLocale::ZhCn,
        }
    }
}

impl MiniPlayerStateSnapshot {
    /// Timestamp-only updates do not change a paused transport's presentation.
    pub fn needs_repaint(&self, next: &Self) -> bool {
        next.is_playing
            || next.is_loading
            || self.is_playing != next.is_playing
            || self.is_loading != next.is_loading
            || self.is_live != next.is_live
            || self.current_time != next.current_time
            || self.duration != next.duration
            || self.playback_rate != next.playback_rate
            || self.volume != next.volume
            || self.play_mode != next.play_mode
            || self.track != next.track
            || self.favorite_available != next.favorite_available
            || self.favorite_liked != next.favorite_liked
            || self.favorite_loading != next.favorite_loading
            || self.dominant_color != next.dominant_color
            || self.queue_index != next.queue_index
            || self.queue_length != next.queue_length
            || self.locale != next.locale
    }

    /// Clamps numeric fields, queue bounds, and dominant hex color per `normalizeMiniPlayerStateSnapshot`.
    pub fn normalized(mut self) -> Self {
        self.duration = if self.duration.is_finite() {
            self.duration.clamp(0.0, MAX_PLAYBACK_SECONDS)
        } else {
            0.0
        };
        let time_cap = if self.duration > 0.0 {
            self.duration
        } else {
            MAX_PLAYBACK_SECONDS
        };
        self.current_time = if self.current_time.is_finite() {
            self.current_time.clamp(0.0, time_cap)
        } else {
            0.0
        };
        self.playback_rate = if self.playback_rate.is_finite() {
            self.playback_rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            0.7
        };
        self.queue_length = self.queue_length.min(MAX_QUEUE_LENGTH);
        let max_idx = if self.queue_length == 0 {
            -1
        } else {
            (self.queue_length - 1) as isize
        };
        self.queue_index = self.queue_index.clamp(-1, max_idx);
        if !is_six_digit_hex(&self.dominant_color) {
            self.dominant_color = DEFAULT_DOMINANT_COLOR.to_string();
        }
        if let Some(track) = self.track.as_mut() {
            let ui_locale = ui_locale_from_app(self.locale);
            if track.title.trim().is_empty() {
                track.title = l(ui_locale, "未知曲目", "Unknown Track").to_string();
            }
            if track.artist.trim().is_empty() {
                track.artist = l(ui_locale, "未知艺术家", "Unknown Artist").to_string();
            }
            track.sample_rate = track
                .sample_rate
                .filter(|&r| r > 0)
                .map(|r| r.min(MAX_SAMPLE_RATE_HZ));
            track.bit_depth = track.bit_depth.filter(|&b| b > 0).map(|b| b.min(64));
        }
        self
    }

    /// Interpolates current playback position at `now_ms` based on `received_at_ms`.
    pub fn estimate_playback_time(&self, now_ms: u64, received_at_ms: u64) -> f64 {
        if !self.is_playing || self.is_loading || self.duration <= 0.0 {
            return self.current_time;
        }
        let anchor = self.captured_at_ms.unwrap_or(received_at_ms);
        // Cap extrapolation to 250ms so lyrics/progress wait if audio stalls or buffers.
        let elapsed_s = (now_ms.saturating_sub(anchor) as f64 / 1000.0).min(0.25);
        let advanced = self.current_time + elapsed_s * self.playback_rate;
        if self.duration > 0.0 {
            advanced.clamp(0.0, self.duration)
        } else {
            advanced.max(0.0)
        }
    }
}

/// Transport/playback commands emitted by Mini Player and Dynamic Island.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum MiniPlayerCommand {
    TogglePlay,
    Play,
    Pause,
    Previous,
    Next,
    CyclePlayMode,
    SetPlayMode { value: MiniPlayerPlayMode },
    ToggleFavorite,
    Seek { value: f64 },
    SetVolume { value: f64 },
}

/// Callback sink invoked when any secondary window emits a playback command.
pub type MiniPlayerCommandCallback = Arc<dyn Fn(MiniPlayerCommand) + Send + Sync>;

/// Temporary non-persisted theme override applied when a Rhine Experience plugin owns the UI
/// (`src/shared/experienceWindow.ts` & `src/renderer/src/assets/rhineWindows.css`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceWindowTheme {
    #[default]
    Default,
    Rhine,
    RhineNight,
}

impl ExperienceWindowTheme {
    /// Parses wire string (`"rhine"` | `"rhine-night"` | fallback `"default"`).
    pub fn from_wire(raw: &str) -> Self {
        match raw.trim() {
            "rhine" => Self::Rhine,
            "rhine-night" => Self::RhineNight,
            _ => Self::Default,
        }
    }

    /// Returns `true` when Rhine Experience square override styling is active.
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Default)
    }

    /// Resolves exact palette colors matching `rhineWindows.css`.
    pub const fn palette(self) -> Option<RhineExperiencePalette> {
        match self {
            Self::Default => None,
            Self::Rhine => Some(RhineExperiencePalette {
                ink: "#232722",
                muted: "#74786f",
                line_rgba: (42, 49, 42, 0.20),
                accent: "#b56834",
                surface: "#efede7",
                panel_rgba: (245, 244, 239, 0.98),
                corner_radius_px: 2.0,
            }),
            Self::RhineNight => Some(RhineExperiencePalette {
                ink: "#e9eef2",
                muted: "#9caabd",
                line_rgba: (208, 226, 243, 0.20),
                accent: "#d9ad7d",
                surface: "#162234",
                panel_rgba: (17, 27, 42, 0.97),
                corner_radius_px: 2.0,
            }),
        }
    }
}

/// Color & corner-radius constants for Rhine Experience temporary satellite override.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RhineExperiencePalette {
    pub ink: &'static str,
    pub muted: &'static str,
    pub line_rgba: (u8, u8, u8, f32),
    pub accent: &'static str,
    pub surface: &'static str,
    pub panel_rgba: (u8, u8, u8, f32),
    pub corner_radius_px: f32,
}

impl RhineExperiencePalette {
    pub fn ink_hsla(&self) -> Hsla {
        css_to_hsla(self.ink, 1.0)
    }

    pub fn muted_hsla(&self) -> Hsla {
        css_to_hsla(self.muted, 1.0)
    }

    pub fn accent_hsla(&self) -> Hsla {
        css_to_hsla(self.accent, 1.0)
    }

    pub fn surface_hsla(&self) -> Hsla {
        css_to_hsla(self.surface, 1.0)
    }

    pub fn line_hsla(&self) -> Hsla {
        let (r, g, b, a) = self.line_rgba;
        hsla_from_rgb_u8(r, g, b, a)
    }

    pub fn panel_hsla(&self) -> Hsla {
        let (r, g, b, a) = self.panel_rgba;
        hsla_from_rgb_u8(r, g, b, a)
    }
}

/// Validates `#rrggbb` six-digit hexadecimal color literal.
pub fn is_six_digit_hex(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Normalizes `#rrggbb` color string or falls back to `fallback`.
pub fn normalize_hex_color(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if is_six_digit_hex(trimmed) {
        trimmed.to_string()
    } else {
        fallback.to_string()
    }
}

/// Parses a CSS color string (`#rgb`, `#rrggbb`, `rgb(...)`, etc.) to `Hsla` with an alpha multiplier.
pub fn css_to_hsla(color: &str, alpha_multiplier: f32) -> Hsla {
    let mut hsla = parse_css_color(color)
        .or_else(|| parse_theme_rgb(color).map(theme_rgb_to_hsla))
        .unwrap_or(Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 1.0,
        });
    hsla.a = (hsla.a * alpha_multiplier).clamp(0.0, 1.0);
    hsla
}

/// Converts `twilight_theme::ThemeRgbColor` into GPUI `Hsla`.
pub fn theme_rgb_to_hsla(c: ThemeRgbColor) -> Hsla {
    hsla_from_rgb_u8(
        c.r.round().clamp(0.0, 255.0) as u8,
        c.g.round().clamp(0.0, 255.0) as u8,
        c.b.round().clamp(0.0, 255.0) as u8,
        c.a.clamp(0.0, 1.0) as f32,
    )
}

/// Scales RGB channels of a hex color by `factor` (`brightness`).
pub fn scale_hex_color(hex: &str, factor: f64) -> String {
    let parsed = parse_theme_rgb(hex).unwrap_or(ThemeRgbColor::new(10.0, 12.0, 16.0, 1.0));
    let safe_factor = if factor.is_finite() {
        factor.clamp(0.0, 4.0)
    } else {
        1.0
    };
    theme_rgb_to_hex(ThemeRgbColor::new(
        (parsed.r * safe_factor).clamp(0.0, 255.0),
        (parsed.g * safe_factor).clamp(0.0, 255.0),
        (parsed.b * safe_factor).clamp(0.0, 255.0),
        1.0,
    ))
}

/// Mixes two hex colors with `ratio` (`0.0` = `a`, `1.0` = `b`).
pub fn mix_hex_colors(a: &str, b: &str, ratio: f64) -> String {
    let ca = parse_theme_rgb(a).unwrap_or(ThemeRgbColor::new(10.0, 12.0, 16.0, 1.0));
    let cb = parse_theme_rgb(b).unwrap_or(ThemeRgbColor::new(10.0, 12.0, 16.0, 1.0));
    theme_rgb_to_hex(mix_theme_colors(ca, cb, ratio))
}

/// Computes HSL chroma proxy (`max(r, g, b) - min(r, g, b)`) in `0..=255`.
pub fn hex_chroma(hex: &str) -> f64 {
    let c = parse_theme_rgb(hex).unwrap_or(ThemeRgbColor::new(0.0, 0.0, 0.0, 1.0));
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    max - min
}

/// Picks accessible primary (`#ffffff` or `#1b2034`) and muted (`>= 4.5:1`) text hex colors over `surface`.
pub fn readable_text_colors(surface_hex: &str) -> (String, String) {
    let norm_surface = normalize_hex_color(surface_hex, "#11121d");
    let surface =
        parse_theme_rgb(&norm_surface).unwrap_or(ThemeRgbColor::new(17.0, 18.0, 29.0, 1.0));
    let light_hex = "#ffffff";
    let dark_hex = "#1b2034";
    let light_ratio = theme_contrast_ratio(light_hex, &norm_surface, &norm_surface).unwrap_or(1.0);
    let dark_ratio = theme_contrast_ratio(dark_hex, &norm_surface, &norm_surface).unwrap_or(1.0);
    let (primary_hex, primary) = if light_ratio >= dark_ratio {
        (light_hex, ThemeRgbColor::new(255.0, 255.0, 255.0, 1.0))
    } else {
        (dark_hex, ThemeRgbColor::new(27.0, 32.0, 52.0, 1.0))
    };
    let mixed_muted_hex = theme_rgb_to_hex(mix_theme_colors(primary, surface, 0.34));
    let muted_hex = if theme_contrast_ratio(&mixed_muted_hex, &norm_surface, &norm_surface)
        .unwrap_or(1.0)
        >= 4.5
    {
        mixed_muted_hex
    } else {
        primary_hex.to_string()
    };
    (primary_hex.to_string(), muted_hex)
}

/// Steps `accent` lightness in HSL toward `text` by 5% increments (max 20 steps) until WCAG contrast
/// against `surface` meets `min_ratio` (default `3.0` for non-text UI indicators).
///
/// Mirrors `ensureAccentContrast` in `mini-player/presentation.ts`.
pub fn ensure_wcag_accent_contrast(
    accent_hex: &str,
    surface_hex: &str,
    text_hex: &str,
    min_ratio: f64,
) -> String {
    let norm_accent = normalize_hex_color(accent_hex, DEFAULT_DOMINANT_COLOR);
    let norm_surface = normalize_hex_color(surface_hex, "#11121d");
    let norm_text = normalize_hex_color(text_hex, "#ffffff");

    if theme_contrast_ratio(&norm_accent, &norm_surface, &norm_surface).unwrap_or(0.0) >= min_ratio
    {
        return norm_accent;
    }

    let accent =
        parse_theme_rgb(&norm_accent).unwrap_or(ThemeRgbColor::new(143.0, 168.0, 181.0, 1.0));
    let surface =
        parse_theme_rgb(&norm_surface).unwrap_or(ThemeRgbColor::new(17.0, 18.0, 29.0, 1.0));
    let text = parse_theme_rgb(&norm_text).unwrap_or(ThemeRgbColor::new(255.0, 255.0, 255.0, 1.0));

    let (hue, sat, lightness) = rgb_to_hsl(accent);
    let direction = if theme_relative_luminance(text) >= theme_relative_luminance(surface) {
        1.0
    } else {
        -1.0
    };
    for step in 1..=20 {
        let candidate_l = (lightness + direction * f64::from(step) * 0.05).clamp(0.0, 1.0);
        let candidate_hex = theme_rgb_to_hex(hsl_to_rgb(hue, sat, candidate_l));
        if theme_contrast_ratio(&candidate_hex, &norm_surface, &norm_surface).unwrap_or(0.0)
            >= min_ratio
        {
            return candidate_hex;
        }
    }
    norm_text
}

fn rgb_to_hsl(c: ThemeRgbColor) -> (f64, f64, f64) {
    let r = (c.r / 255.0).clamp(0.0, 1.0);
    let g = (c.g / 255.0).clamp(0.0, 1.0);
    let b = (c.b / 255.0).clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() <= f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() <= f64::EPSILON {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() <= f64::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> ThemeRgbColor {
    if s <= f64::EPSILON {
        let v = (l * 255.0).round();
        return ThemeRgbColor::new(v, v, v, 1.0);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |mut t: f64| -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    ThemeRgbColor::new(
        (hue_to_rgb(h + 1.0 / 3.0) * 255.0).round(),
        (hue_to_rgb(h) * 255.0).round(),
        (hue_to_rgb(h - 1.0 / 3.0) * 255.0).round(),
        1.0,
    )
}

/// Formats elapsed playback seconds as `M:SS` (`0:00` when negative or non-finite).
pub fn format_time_mm_ss(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }
    let whole = seconds.floor() as u64;
    let minutes = whole / 60;
    let secs = whole % 60;
    format!("{minutes}:{secs:02}")
}

/// Formats remaining time as `-M:SS` when duration is known.
pub fn format_remaining_mm_ss(current_seconds: f64, duration_seconds: f64) -> String {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return "0:00".to_string();
    }
    let remaining = (duration_seconds - current_seconds.max(0.0)).max(0.0);
    format!("-{}", format_time_mm_ss(remaining))
}

/// Resolves the best fallback font family list for GPUI text rendering.
pub fn normalize_font_family_stack(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "MiSans".to_string();
    }
    let first = trimmed
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or("MiSans")
        .trim_matches(|c| c == '\'' || c == '"');
    if first.is_empty() {
        "MiSans".to_string()
    } else {
        first.to_string()
    }
}

/// Screen/work-area rectangle in logical pixels used for cross-platform placement tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LogicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl LogicalRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn to_gpui_bounds(self) -> Bounds<Pixels> {
        Bounds::new(
            Point::new(px(self.x as f32), px(self.y as f32)),
            Size::new(px(self.width.max(1) as f32), px(self.height.max(1) as f32)),
        )
    }

    pub fn to_win32_rect(self) -> twilight_win32::window_ops::Win32Rect {
        twilight_win32::window_ops::Win32Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    pub fn from_win32_rect(r: twilight_win32::window_ops::Win32Rect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

/// Constructs transparent frameless GPUI `WindowOptions` shared by all companion popup windows.
pub fn companion_popup_window_options(
    bounds: LogicalRect,
    resizable: bool,
    min_size: Option<(f32, f32)>,
    focus: bool,
    show: bool,
    app_id: &str,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds.to_gpui_bounds())),
        titlebar: None,
        focus,
        show,
        kind: WindowKind::PopUp,
        inactive_frame_interval: None,
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        is_movable: false,
        app_owns_titlebar_drag: false,
        is_resizable: resizable,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(app_id.to_string()),
        window_min_size: min_size.map(|(w, h)| size(px(w), px(h))),
        ..Default::default()
    }
}

/// Extracts the underlying Win32 `HWND` from an active GPUI `Window`.
#[cfg(target_os = "windows")]
pub fn extract_win32_hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortableWindowHandle(pub usize);

#[cfg(not(target_os = "windows"))]
pub fn extract_win32_hwnd(window: &Window) -> Option<PortableWindowHandle> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let raw = match handle.as_raw() {
        RawWindowHandle::Xlib(handle) => handle.window as usize,
        RawWindowHandle::Xcb(handle) => handle.window.get() as usize,
        RawWindowHandle::Wayland(handle) => handle.surface.as_ptr() as usize,
        RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr() as usize,
        RawWindowHandle::UiKit(handle) => handle.ui_view.as_ptr() as usize,
        _ => return None,
    };
    (raw != 0).then_some(PortableWindowHandle(raw))
}

/// Applies Win32 topmost Z-order and optional `WS_EX_TOOLWINDOW` (skip-taskbar) style to `hwnd`.
#[cfg(target_os = "windows")]
pub fn apply_win32_topmost_and_taskbar(
    hwnd: HWND,
    always_on_top: bool,
    show_in_taskbar: bool,
) -> twilight_win32::Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(twilight_win32::Win32Error::InvalidArgument(
            "invalid HWND".into(),
        ));
    }
    let current_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let next_ex = if show_in_taskbar {
        current_ex & !WS_EX_TOOLWINDOW.0
    } else {
        current_ex | WS_EX_TOOLWINDOW.0
    };
    if next_ex != current_ex {
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
        }
    }
    let insert_after = if always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )?;
    }
    Ok(())
}

/// Moves and resizes a Win32 window atomically via `SetWindowPos(..., SWP_NOACTIVATE)`.
#[cfg(target_os = "windows")]
pub fn move_win32_window(hwnd: HWND, rect: LogicalRect) -> twilight_win32::Win32Result<()> {
    if hwnd.is_invalid() {
        return Err(twilight_win32::Win32Error::InvalidArgument(
            "invalid HWND".into(),
        ));
    }
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.x,
            rect.y,
            rect.width.max(1),
            rect.height.max(1),
            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        )?;
    }
    Ok(())
}

/// Single-flight gate ensuring at most one delayed frame refresh timer is queued per window.
#[derive(Debug, Clone, Default)]
pub struct FrameRefreshGate {
    pending: Arc<std::sync::atomic::AtomicBool>,
}

/// Triggers an asynchronous window close/refresh helper cleanly on `cx` when needed, deduplicated
/// by `gate` so multiple re-renders cannot fan out exponential background timers.
pub fn schedule_gpui_refresh_tick<T: 'static>(
    gate: &FrameRefreshGate,
    delay: std::time::Duration,
    cx: &mut gpui::Context<T>,
    on_tick: impl FnOnce(&mut T, &mut Window, &mut gpui::Context<T>) + 'static,
    window: &mut Window,
) {
    if gate.pending.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let weak_win = Window::window_handle(window);
    let weak_entity = cx.entity().downgrade();
    let pending_flag = gate.pending.clone();
    cx.spawn(async move |_this, cx| {
        cx.background_executor().timer(delay).await;
        pending_flag.store(false, std::sync::atomic::Ordering::Release);
        let _ = cx.update_window(weak_win, |_, window, cx| {
            let _ = weak_entity.update(cx, |entity, cx| {
                on_tick(entity, window, cx);
                cx.notify();
            });
        });
    })
    .detach();
}

#[derive(Default)]
struct ThemedScrubDragState {
    bounds: Arc<Mutex<Bounds<Pixels>>>,
    dragging: Arc<Mutex<bool>>,
}

/// Companion-window scrub/slider rail obeying custom per-window accent and track colors.
#[derive(IntoElement)]
pub(crate) struct ThemedScrubBar {
    id: ElementId,
    percent: f64,
    track_bg: Hsla,
    fill_bg: Hsla,
    idle_height: f32,
    hover_height: f32,
    hit_height: f32,
    bottom_edge: bool,
    thumb: Option<(Hsla, f32)>,
    persistent_thumb: bool,
    pointer_inset: Option<f32>,
    disabled: bool,
    keyboard_step: f64,
    keyboard_value: Option<f64>,
    focus: Option<gpui::FocusHandle>,
    label: Option<SharedString>,
    on_scrub: Option<Rc<dyn Fn(f64, bool, &mut Window, &mut App)>>,
}

impl ThemedScrubBar {
    pub fn new(id: impl Into<ElementId>, percent: f64, track_bg: Hsla, fill_bg: Hsla) -> Self {
        Self {
            id: id.into(),
            percent: percent.clamp(0.0, 100.0),
            track_bg,
            fill_bg,
            idle_height: 3.0,
            hover_height: 4.0,
            hit_height: 16.0,
            bottom_edge: false,
            thumb: None,
            persistent_thumb: false,
            pointer_inset: None,
            disabled: false,
            keyboard_step: 1.0,
            keyboard_value: None,
            focus: None,
            label: None,
            on_scrub: None,
        }
    }

    pub fn heights(mut self, idle: f32, hover: f32, hit: f32) -> Self {
        self.idle_height = idle.max(1.0);
        self.hover_height = hover.max(self.idle_height);
        self.hit_height = hit.max(self.hover_height);
        self
    }

    pub fn bottom_edge(mut self, bottom: bool) -> Self {
        self.bottom_edge = bottom;
        self
    }

    pub fn thumb(mut self, color: Hsla, size_px: f32) -> Self {
        self.thumb = Some((color, size_px));
        self
    }

    pub fn persistent_thumb(mut self) -> Self {
        self.persistent_thumb = true;
        self
    }

    /// Native HTML ranges reserve half the thumb width at both ends of the hit rail.
    pub fn pointer_inset(mut self, inset: f32) -> Self {
        self.pointer_inset = Some(inset.max(0.));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn track_focus(mut self, focus: &gpui::FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn keyboard(mut self, label: impl Into<SharedString>, step_percent: f64) -> Self {
        self.label = Some(label.into());
        self.keyboard_step = step_percent;
        self
    }

    /// Keeps keyboard input anchored to the actual value when the painted rail is smoothed.
    pub fn keyboard_value(mut self, percent: f64) -> Self {
        self.keyboard_value = Some(percent.clamp(0.0, 100.0));
        self
    }

    pub fn on_scrub(
        mut self,
        handler: impl Fn(f64, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scrub = Some(Rc::new(handler));
        self
    }
}

fn scrub_pointer_percent(bounds: &Bounds<Pixels>, pointer_x: Pixels) -> f64 {
    if bounds.size.width <= px(0.0) {
        return 0.0;
    }
    let ratio = ((pointer_x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0);
    f64::from(ratio) * 100.0
}

impl RenderOnce for ThemedScrubBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill_pct = self.percent.clamp(0.0, 100.0) as f32;
        let state_key = ElementId::Name(SharedString::from(format!("{}-scrub-state", self.id)));
        let drag_entity =
            window.use_keyed_state(state_key, cx, |_, _| ThemedScrubDragState::default());
        let (bounds_slot, dragging_slot) = {
            let state = drag_entity.read(cx);
            (state.bounds.clone(), state.dragging.clone())
        };
        let is_scrubbing = dragging_slot.lock().map(|g| *g).unwrap_or(false);
        let group_name = SharedString::from(format!("themed-scrub-{}", self.id));

        let mut track = div()
            .relative()
            .w_full()
            .h(px(if is_scrubbing {
                self.hover_height
            } else {
                self.idle_height
            }))
            .rounded_full()
            .bg(self.track_bg)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(fill_pct * 0.01))
                    .rounded_full()
                    .bg(self.fill_bg),
            );

        if !self.disabled && (self.hover_height - self.idle_height).abs() > 0.1 {
            let h_px = px(self.hover_height);
            track = track.group_hover(group_name.clone(), move |s| s.h(h_px));
        }

        let mut rail = div()
            .relative()
            .w_full()
            .h(px(self.hit_height))
            .flex()
            .items_center()
            .when(self.bottom_edge, |d| d.items_end())
            .child(track);

        if !self.disabled
            && let Some((thumb_color, thumb_sz)) = self.thumb
        {
            let mut thumb = div()
                .absolute()
                .top(px((self.hit_height - thumb_sz) * 0.5))
                .left(gpui::relative(fill_pct * 0.01))
                .ml(px(if self.persistent_thumb {
                    -thumb_sz * fill_pct * 0.01
                } else {
                    -thumb_sz * 0.5
                }))
                .size(px(thumb_sz))
                .rounded_full()
                .bg(thumb_color)
                .shadow(vec![BoxShadow {
                    color: hsla_from_rgb_u8(0, 0, 0, 0.35),
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .opacity(if is_scrubbing || self.persistent_thumb {
                    1.0
                } else {
                    0.0
                });
            if !is_scrubbing {
                thumb = thumb.group_hover(group_name.clone(), |s| s.opacity(1.0));
            }
            rail = rail.child(thumb);
        }

        let aria_label = self.label.unwrap_or_else(|| {
            l(
                ActiveLocaleState::current(cx),
                "播放进度",
                "Playback progress",
            )
            .into()
        });
        let mut wrap = div()
            .id(self.id)
            .role(gpui::Role::Slider)
            .aria_label(aria_label)
            .aria_value(format!("{:.1}%", self.percent))
            .relative()
            .w_full()
            .h(px(self.hit_height))
            .child(rail);

        if !self.disabled {
            if let Some(focus) = &self.focus {
                // GPUI uses the tracked handle's tab stop instead of the div's.
                wrap = wrap.track_focus(&focus.clone().tab_stop(true));
            }
            let on_key = self.on_scrub.clone();
            let value = self.keyboard_value.unwrap_or(self.percent);
            let step = self.keyboard_step;
            let focus = self.fill_bg;
            wrap = wrap
                .cursor_pointer()
                .group(group_name)
                .focusable()
                .tab_stop(true)
                .on_click(|_, _, cx| cx.stop_propagation())
                .focus_visible(move |s| s.rounded(px(4.)).bg(focus.opacity(0.16)))
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let next = match event.keystroke.key.as_str() {
                        "left" | "down" => value - step,
                        "right" | "up" => value + step,
                        "pageup" => value + 10.0,
                        "pagedown" => value - 10.0,
                        "home" => 0.0,
                        "end" => 100.0,
                        _ => return,
                    };
                    if let Some(cb) = &on_key {
                        cb(next.clamp(0.0, 100.0), true, window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                });
            let b_canvas = bounds_slot.clone();
            let d_canvas = dragging_slot.clone();
            let on_move = self.on_scrub.clone();
            let b_down = bounds_slot.clone();
            let d_down = dragging_slot.clone();
            let on_down = self.on_scrub.clone();
            let focus_down = self.focus.clone();
            let b_up = bounds_slot.clone();
            let d_up = dragging_slot.clone();
            let on_up = self.on_scrub.clone();
            let b_out = bounds_slot;
            let d_out = dragging_slot;
            let on_out = self.on_scrub;
            let pointer_inset = self.pointer_inset.unwrap_or_else(|| {
                if self.persistent_thumb {
                    self.thumb.map_or(0., |(_, size)| size * 0.5)
                } else {
                    0.
                }
            });

            wrap = wrap
                .child(
                    canvas(
                        move |mut bounds, _, _| {
                            bounds.origin.x += px(pointer_inset);
                            bounds.size.width =
                                (bounds.size.width - px(pointer_inset * 2.)).max(px(1.));
                            bounds
                        },
                        move |_, bounds, win, _| {
                            if let Ok(mut guard) = b_canvas.lock() {
                                *guard = bounds;
                            }
                            let b_evt = b_canvas.clone();
                            let d_evt = d_canvas.clone();
                            let cb_evt = on_move.clone();
                            win.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, app| {
                                let active = d_evt.lock().map(|g| *g).unwrap_or(false);
                                if phase == DispatchPhase::Bubble && active && ev.dragging() {
                                    if let (Ok(rect), Some(cb)) = (b_evt.lock(), &cb_evt) {
                                        cb(
                                            scrub_pointer_percent(&rect, ev.position.x),
                                            false,
                                            window,
                                            app,
                                        );
                                    }
                                }
                            });
                        },
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, win, app| {
                    app.stop_propagation();
                    if let Some(focus) = &focus_down {
                        win.focus(focus, app);
                    }
                    if let Ok(mut guard) = d_down.lock() {
                        *guard = true;
                    }
                    if let (Ok(rect), Some(cb)) = (b_down.lock(), &on_down) {
                        cb(scrub_pointer_percent(&rect, ev.position.x), false, win, app);
                    }
                })
                // Commit before click handlers stop bubbling; otherwise a normal release
                // inside the rail leaves the optimistic drag active indefinitely.
                .capture_any_mouse_up(move |ev: &MouseUpEvent, win, app| {
                    if ev.button != MouseButton::Left {
                        return;
                    }
                    let was_dragging = d_up
                        .lock()
                        .map(|mut g| {
                            let prev = *g;
                            *g = false;
                            prev
                        })
                        .unwrap_or(false);
                    if was_dragging && let (Ok(rect), Some(cb)) = (b_up.lock(), &on_up) {
                        cb(scrub_pointer_percent(&rect, ev.position.x), true, win, app);
                    }
                })
                .on_mouse_up_out(MouseButton::Left, move |ev: &MouseUpEvent, win, app| {
                    let was_dragging = d_out
                        .lock()
                        .map(|mut g| {
                            let prev = *g;
                            *g = false;
                            prev
                        })
                        .unwrap_or(false);
                    if was_dragging && let (Ok(rect), Some(cb)) = (b_out.lock(), &on_out) {
                        cb(scrub_pointer_percent(&rect, ev.position.x), true, win, app);
                    }
                });
        }

        wrap
    }
}

/// Placeholder helper ensuring `App` type stays imported for cross-platform builds.
#[inline]
pub fn _app_marker(_: &App) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experience_theme_quality_summary_and_clock_estimation() {
        let day = ExperienceWindowTheme::from_wire("rhine")
            .palette()
            .expect("rhine palette");
        assert_eq!(day.surface, "#efede7");
        assert_eq!(day.accent, "#b56834");
        assert!((day.corner_radius_px - 2.0).abs() < 1e-6);

        let night = ExperienceWindowTheme::from_wire("rhine-night")
            .palette()
            .expect("rhine-night palette");
        assert_eq!(night.surface, "#162234");
        assert_eq!(night.accent, "#d9ad7d");
        assert!(ExperienceWindowTheme::Default.palette().is_none());

        let hi_res = MiniPlayerTrackSnapshot {
            id: "1".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            album_artist: String::new(),
            track_number: 1,
            cover: None,
            format: Some("flac".into()),
            sample_rate: Some(96_000),
            bit_depth: Some(24),
            cover_source: None,
        }
        .quality_summary();
        assert!(hi_res.is_hi_res);
        assert_eq!(hi_res.label, "Hi-Res");
        assert_eq!(hi_res.spec, "FLAC · 24bit · 96kHz");

        let state = MiniPlayerStateSnapshot {
            captured_at_ms: Some(1_000),
            is_playing: true,
            current_time: 10.0,
            duration: 200.0,
            playback_rate: 1.5,
            ..Default::default()
        };
        assert_eq!(state.estimate_playback_time(1_125, 1_000), 10.1875);
        assert_eq!(state.estimate_playback_time(1_250, 1_000), 10.375);
        assert_eq!(state.estimate_playback_time(3_000, 1_000), 10.375);

        let without_live: MiniPlayerStateSnapshot =
            serde_json::from_str(r#"{"isPlaying":true,"duration":24.0}"#).unwrap();
        assert!(!without_live.is_live);

        let with_live: MiniPlayerStateSnapshot =
            serde_json::from_str(r#"{"isPlaying":true,"isLive":true,"duration":24.0}"#).unwrap();
        assert!(with_live.is_live);
        let roundtrip = serde_json::to_value(&with_live).unwrap();
        assert_eq!(roundtrip["isLive"], serde_json::json!(true));
        assert_eq!(without_live.locale, AppLocale::ZhCn);

        assert_eq!(
            MiniPlayerPlayMode::Sequential.localized_label(AppLocale::EnUs),
            "Sequential"
        );
        assert_eq!(
            MiniPlayerPlayMode::Heart.localized_label(AppLocale::EnUs),
            "Heart Mode"
        );
        let en_normalized = MiniPlayerStateSnapshot {
            locale: AppLocale::EnUs,
            track: Some(MiniPlayerTrackSnapshot {
                id: "t1".into(),
                title: "   ".into(),
                artist: "".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
        .normalized();
        let tr = en_normalized.track.expect("track");
        assert_eq!(tr.title, "Unknown Track");
        assert_eq!(tr.artist, "Unknown Artist");
    }
}

/// Modal RGB picker shared by the main appearance workspace and the companion editor.
#[cfg(windows)]
pub fn choose_rgb_color(raw: isize, seed: &str) -> Result<Option<String>, String> {
    choose_rgb_color_for_locale(raw, seed, twilight_win32::locale::active_locale())
}

/// Locale-aware modal RGB picker shared by the main appearance workspace and the companion editor.
#[cfg(windows)]
pub fn choose_rgb_color_for_locale(
    raw: isize,
    seed: &str,
    locale: twilight_win32::Win32Locale,
) -> Result<Option<String>, String> {
    use windows::Win32::{
        Foundation::{COLORREF, HWND},
        UI::Controls::Dialogs::{
            CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, CommDlgExtendedError,
        },
    };
    let rgb = seed
        .strip_prefix('#')
        .and_then(|v| u32::from_str_radix(v, 16).ok())
        .unwrap_or(0);
    let swap = |v: u32| ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 255);
    let mut custom = [COLORREF(0xffffff); 16];
    let mut dlg = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: HWND(raw as _),
        rgbResult: COLORREF(swap(rgb)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut dlg) }.as_bool() {
        Ok(Some(format!("#{:06x}", swap(dlg.rgbResult.0))))
    } else {
        let e = unsafe { CommDlgExtendedError() };
        if e.0 == 0 {
            Ok(None)
        } else {
            Err(if locale.is_en() {
                format!("Unable to open color picker: {}", e.0)
            } else {
                format!("颜色选择器无法打开：{}", e.0)
            })
        }
    }
}
