//! Responsive Mini Player window (`mini-player`) and right-docked `MiniPlayerCustomizer`.
//!
//! Supports `300..=900 × 88..=520` bounds (default `440×184`), 4 responsive container forms
//! (`compact` `360×88`, `standard` `440×184`, `wide` `640×260`, `poster` `300×480`), `aurora-glass`
//! & `porcelain` styles, WCAG `3:1` accent contrast stepper, `tau=160ms` smoothed progress, wheel
//! `±5%` volume HUD (`1100ms`), corner-anchored resize, right-docked `MiniPlayerCustomizer`
//! (`>= 520×340`), DX11 `LiquidGlassBox`, and `rhine-experience-window` override styling.

#[path = "mini_editor.rs"]
mod editor;
#[path="mini_equalizer.rs"] mod equalizer;
#[path="mini_marquee.rs"] mod marquee;
#[path="mini_meta_swap.rs"] mod meta_swap;
#[path="mini_art_swap.rs"] mod art_swap;
#[cfg(feature="visual-tests")] pub use meta_swap::MetaCaptureTime;
#[cfg(feature="visual-tests")] pub use marquee::MarqueeCaptureTime;
#[path="mini_favorite.rs"] mod favorite;
#[cfg(feature="visual-tests")] pub use favorite::FavoriteCaptureClock;
#[cfg(feature="visual-tests")]
pub struct EqualizerCaptureTime(pub f32);
#[cfg(feature="visual-tests")]
impl gpui::Global for EqualizerCaptureTime {}

#[path = "mini_material.rs"]
mod material;
use crate::common::{
    DEFAULT_DOMINANT_COLOR, ExperienceWindowTheme, FrameRefreshGate, LogicalRect,
    MiniPlayerCommand, MiniPlayerCommandCallback, MiniPlayerStateSnapshot, ThemedScrubBar,
    companion_popup_window_options, css_to_hsla, ensure_wcag_accent_contrast,
    format_remaining_mm_ss, format_time_mm_ss, hex_chroma, mix_hex_colors,
    normalize_font_family_stack, normalize_hex_color, readable_text_colors, resolve_window_locale,
    scale_hex_color, schedule_gpui_refresh_tick,
};
pub use editor::{EditorSession, InlineMiniEditor};
use gpui::prelude::*;
use gpui::{
    AnimationExt, Bounds, BoxShadow, Context, Div, FontWeight, Hsla, MouseButton, Pixels, Render, SharedString,
    Window, WindowOptions, div, point, px,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_gpu_fx::MaterialTone;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{LiquidGlassBox, SmoothedValue, ThemeIcon, UiLocale, hsla_from_rgb_u8, l};

#[cfg(target_os = "windows")]
use crate::common::{apply_win32_topmost_and_taskbar, extract_win32_hwnd, move_win32_window};

/// Minimum & maximum dimensions enforced for Mini Player (`300..=900 × 88..=520`).
pub const MINI_PLAYER_MIN_WIDTH: i32 = 300;
pub const MINI_PLAYER_MAX_WIDTH: i32 = 900;
pub const MINI_PLAYER_MIN_HEIGHT: i32 = 88;
pub const MINI_PLAYER_MAX_HEIGHT: i32 = 520;

/// Default Mini Player size (`440×184`).
pub const DEFAULT_MINI_PLAYER_WIDTH: i32 = 440;
pub const DEFAULT_MINI_PLAYER_HEIGHT: i32 = 184;
/// Work-area corner margin (`22px`) when initially positioned.
pub const MINI_PLAYER_DEFAULT_CORNER_GAP_PX: i32 = 22;
/// DPI rounding echo slack (`4px`) for bounds echo detection.
pub const MINI_PLAYER_BOUNDS_ECHO_SLACK_PX: i32 = 4;
/// Minimum bounds when right-docked `MiniPlayerCustomizer` is open (`520×340`).
pub const CUSTOMIZER_MIN_WIDTH: i32 = 520;
pub const CUSTOMIZER_MIN_HEIGHT: i32 = 340;
/// Drag pointer threshold (`3px`).
pub const MINI_PLAYER_DRAG_THRESHOLD_PX: f32 = 3.0;
/// Wheel volume increment (`±5%`).
pub const MINI_PLAYER_VOLUME_STEP: f64 = 0.05;
/// Volume HUD display duration (`1100ms`).
pub const MINI_PLAYER_VOLUME_HUD_MS: u64 = 1_100;

/// Responsive threshold constants matching `mini-player/presentation.ts`.
pub const MINI_PLAYER_STANDARD_MIN_HEIGHT: f32 = 150.0;
pub const MINI_PLAYER_WIDE_MIN_WIDTH: f32 = 600.0;
pub const MINI_PLAYER_WIDE_MIN_HEIGHT: f32 = 230.0;
pub const MINI_PLAYER_POSTER_MIN_HEIGHT: f32 = 320.0;
pub const MINI_PLAYER_POSTER_ASPECT: f32 = 1.15;

pub const DEFAULT_MINI_PLAYER_STYLE_ID: &str = "aurora-glass";
pub const PORCELAIN_MINI_PLAYER_STYLE_ID: &str = "porcelain";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerSizePresetId {
    Strip,
    Card,
    Stage,
    Poster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiniPlayerSizePreset {
    pub id: MiniPlayerSizePresetId,
    pub label: &'static str,
    pub width: i32,
    pub height: i32,
}

impl MiniPlayerSizePreset {
    /// Returns the localized preset label for `locale`.
    pub const fn localized_label(self, locale: UiLocale) -> &'static str {
        match (self.id, locale) {
            (MiniPlayerSizePresetId::Strip, UiLocale::ZhCn) => "条形",
            (MiniPlayerSizePresetId::Strip, UiLocale::EnUs) => "Strip",
            (MiniPlayerSizePresetId::Card, UiLocale::ZhCn) => "卡片",
            (MiniPlayerSizePresetId::Card, UiLocale::EnUs) => "Card",
            (MiniPlayerSizePresetId::Stage, UiLocale::ZhCn) => "舞台",
            (MiniPlayerSizePresetId::Stage, UiLocale::EnUs) => "Stage",
            (MiniPlayerSizePresetId::Poster, UiLocale::ZhCn) => "海报",
            (MiniPlayerSizePresetId::Poster, UiLocale::EnUs) => "Poster",
        }
    }
}

/// All 4 Mini Player form presets cycled by the form switcher button.
pub const MINI_PLAYER_SIZE_PRESETS: [MiniPlayerSizePreset; 4] = [
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Strip,
        label: "条形",
        width: 360,
        height: 88,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Card,
        label: "卡片",
        width: 440,
        height: 184,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Stage,
        label: "舞台",
        width: 640,
        height: 260,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Poster,
        label: "海报",
        width: 300,
        height: 480,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerBackgroundKind {
    Solid,
    Gradient,
    #[default]
    Cover,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerImageFit {
    #[default]
    Cover,
    Contain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerLayoutPreference {
    #[default]
    Auto,
    Compact,
    Standard,
    Wide,
    Poster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerResolvedLayout {
    Compact,
    Standard,
    Wide,
    Poster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerAccentMode {
    #[default]
    Track,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum MiniPlayerTextMode {
    #[default]
    Auto,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerBackgroundSettings {
    pub kind: MiniPlayerBackgroundKind,
    pub solid_color: String,
    pub fallback_color: String,
    pub gradient_start: String,
    pub gradient_end: String,
    pub gradient_angle: f32,
    pub image_url: String,
    pub image_fit: MiniPlayerImageFit,
    pub blur: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub opacity: f32,
    pub overlay_color: String,
    pub overlay_opacity: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerAppearanceSettings {
    pub accent_mode: MiniPlayerAccentMode,
    pub accent_color: String,
    pub text_mode: MiniPlayerTextMode,
    pub primary_text_color: String,
    pub muted_text_color: String,
    pub font_family: String,
    pub surface_opacity: f32,
    pub glass_blur: f32,
    pub corner_radius: f32,
    pub border_width: f32,
    pub border_color: String,
    pub shadow_strength: f32,
    pub shadow_color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerVisibilitySettings {
    pub artwork: bool,
    pub album: bool,
    pub equalizer: bool,
    pub time: bool,
    pub volume: bool,
    pub play_mode: bool,
    pub queue_position: bool,
}

impl Default for MiniPlayerVisibilitySettings {
    fn default() -> Self {
        Self {
            artwork: true,
            album: true,
            equalizer: true,
            time: true,
            volume: true,
            play_mode: true,
            queue_position: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerThemeProfile {
    pub background: MiniPlayerBackgroundSettings,
    pub appearance: MiniPlayerAppearanceSettings,
    #[serde(
        rename = "layout",
        alias = "layoutPreference",
        with = "portable_layout"
    )]
    pub layout_preference: MiniPlayerLayoutPreference,
    pub visibility: MiniPlayerVisibilitySettings,
}

mod portable_layout {
    use super::MiniPlayerLayoutPreference;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    #[derive(Serialize, Deserialize)]
    struct Layout {
        preference: MiniPlayerLayoutPreference,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Profile(Layout),
        Legacy(MiniPlayerLayoutPreference),
    }
    pub fn serialize<S: Serializer>(
        v: &MiniPlayerLayoutPreference,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        Layout { preference: *v }.serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<MiniPlayerLayoutPreference, D::Error> {
        Ok(match Wire::deserialize(d)? {
            Wire::Profile(p) => p.preference,
            Wire::Legacy(v) => v,
        })
    }
}
impl MiniPlayerThemeProfile {
    /// Creates either the `aurora-glass` dark or `porcelain` light built-in profile.
    pub fn built_in(style_id: &str) -> Self {
        if style_id == PORCELAIN_MINI_PLAYER_STYLE_ID {
            Self {
                background: MiniPlayerBackgroundSettings {
                    kind: MiniPlayerBackgroundKind::Cover,
                    solid_color: "#f4f5fb".into(),
                    fallback_color: "#f4f5fb".into(),
                    gradient_start: "#ffffff".into(),
                    gradient_end: "#f1f3fc".into(),
                    gradient_angle: 145.0,
                    image_url: String::new(),
                    image_fit: MiniPlayerImageFit::Cover,
                    blur: 40.0,
                    brightness: 118.0,
                    saturation: 120.0,
                    opacity: 34.0,
                    overlay_color: "#f5f7ff".into(),
                    overlay_opacity: 52.0,
                },
                appearance: MiniPlayerAppearanceSettings {
                    accent_mode: MiniPlayerAccentMode::Custom,
                    accent_color: "#5966d9".into(),
                    text_mode: MiniPlayerTextMode::Auto,
                    primary_text_color: "#1b2034".into(),
                    muted_text_color: "#656a7b".into(),
                    font_family: "'Inter', 'MiSans', 'Microsoft YaHei UI', system-ui, sans-serif"
                        .into(),
                    surface_opacity: 78.0,
                    glass_blur: 20.0,
                    corner_radius: 22.0,
                    border_width: 1.0,
                    border_color: "#d7d9e5".into(),
                    shadow_strength: 35.0,
                    shadow_color: "#1b2034".into(),
                },
                layout_preference: MiniPlayerLayoutPreference::Auto,
                visibility: MiniPlayerVisibilitySettings::default(),
            }
        } else {
            Self {
                background: MiniPlayerBackgroundSettings {
                    kind: MiniPlayerBackgroundKind::Cover,
                    solid_color: "#0a0c10".into(),
                    fallback_color: "#0a0c10".into(),
                    gradient_start: "#1b252b".into(),
                    gradient_end: "#080b0f".into(),
                    gradient_angle: 138.0,
                    image_url: String::new(),
                    image_fit: MiniPlayerImageFit::Cover,
                    blur: 40.0,
                    brightness: 84.0,
                    saturation: 150.0,
                    opacity: 72.0,
                    overlay_color: "#05070b".into(),
                    overlay_opacity: 34.0,
                },
                appearance: MiniPlayerAppearanceSettings {
                    accent_mode: MiniPlayerAccentMode::Track,
                    accent_color: DEFAULT_DOMINANT_COLOR.into(),
                    text_mode: MiniPlayerTextMode::Auto,
                    primary_text_color: "#ffffff".into(),
                    muted_text_color: "#b8b7c2".into(),
                    font_family: "'Inter', 'MiSans', 'Microsoft YaHei UI', system-ui, sans-serif"
                        .into(),
                    surface_opacity: 62.0,
                    glass_blur: 24.0,
                    corner_radius: 22.0,
                    border_width: 1.0,
                    border_color: "rgba(255, 255, 255, 0.10)".into(),
                    shadow_strength: 80.0,
                    shadow_color: "#000000".into(),
                },
                layout_preference: MiniPlayerLayoutPreference::Auto,
                visibility: MiniPlayerVisibilitySettings::default(),
            }
        }
    }

    pub fn normalized(mut self) -> Self {
        self.background.gradient_angle = self.background.gradient_angle.clamp(0.0, 360.0);
        self.background.blur = self.background.blur.clamp(0.0, 40.0);
        self.background.brightness = self.background.brightness.clamp(50.0, 150.0);
        self.background.saturation = self.background.saturation.clamp(0.0, 200.0);
        self.background.opacity = self.background.opacity.clamp(0.0, 100.0);
        self.background.overlay_opacity = self.background.overlay_opacity.clamp(0.0, 90.0);
        self.background.solid_color = normalize_hex_color(&self.background.solid_color, "#0a0c10");
        self.background.fallback_color =
            normalize_hex_color(&self.background.fallback_color, "#0a0c10");
        self.background.gradient_start =
            normalize_hex_color(&self.background.gradient_start, "#1b252b");
        self.background.gradient_end =
            normalize_hex_color(&self.background.gradient_end, "#080b0f");
        self.background.overlay_color =
            normalize_hex_color(&self.background.overlay_color, "#05070b");
        self.appearance.accent_color =
            normalize_hex_color(&self.appearance.accent_color, DEFAULT_DOMINANT_COLOR);
        self.appearance.primary_text_color =
            normalize_hex_color(&self.appearance.primary_text_color, "#ffffff");
        self.appearance.muted_text_color =
            normalize_hex_color(&self.appearance.muted_text_color, "#b8b7c2");
        self.appearance.shadow_color =
            normalize_hex_color(&self.appearance.shadow_color, "#000000");
        self.appearance.surface_opacity = self.appearance.surface_opacity.clamp(40.0, 100.0);
        self.appearance.glass_blur = self.appearance.glass_blur.clamp(0.0, 40.0);
        self.appearance.corner_radius = self.appearance.corner_radius.clamp(0.0, 36.0);
        self.appearance.border_width = self.appearance.border_width.clamp(0.0, 3.0);
        self.appearance.shadow_strength = self.appearance.shadow_strength.clamp(0.0, 100.0);
        let uri = self.background.image_url.trim();
        let valid = uri
            .get(..13)
            .is_some_and(|s| s.eq_ignore_ascii_case("background://"))
            && uri
                .get(13..)
                .and_then(|s| s.split_once('.'))
                .is_some_and(|(id, ext)| {
                    id.len() == 24
                        && id.bytes().all(|c| c.is_ascii_hexdigit())
                        && ["png", "jpg", "webp"]
                            .iter()
                            .any(|x| ext.eq_ignore_ascii_case(x))
                });
        self.background.image_url = if valid {
            uri.to_string()
        } else {
            String::new()
        };
        if self.background.kind == MiniPlayerBackgroundKind::Image
            && self.background.image_url.trim().is_empty()
        {
            self.background.kind = MiniPlayerBackgroundKind::Solid;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerSettings {
    pub window_x: i32,
    pub window_y: i32,
    pub window_width: i32,
    pub window_height: i32,
    pub always_on_top: bool,
    pub show_in_taskbar: bool,
    pub position_locked: bool,
    #[serde(default)]
    pub show_remaining: bool,
    pub active_style_id: String,
    pub profiles: BTreeMap<String, MiniPlayerThemeProfile>,
}

impl Default for MiniPlayerSettings {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            DEFAULT_MINI_PLAYER_STYLE_ID.into(),
            MiniPlayerThemeProfile::built_in(DEFAULT_MINI_PLAYER_STYLE_ID),
        );
        profiles.insert(
            PORCELAIN_MINI_PLAYER_STYLE_ID.into(),
            MiniPlayerThemeProfile::built_in(PORCELAIN_MINI_PLAYER_STYLE_ID),
        );
        Self {
            window_x: -1,
            window_y: -1,
            window_width: DEFAULT_MINI_PLAYER_WIDTH,
            window_height: DEFAULT_MINI_PLAYER_HEIGHT,
            always_on_top: false,
            show_in_taskbar: true,
            position_locked: false,
            show_remaining: false,
            active_style_id: DEFAULT_MINI_PLAYER_STYLE_ID.into(),
            profiles,
        }
    }
}

impl MiniPlayerSettings {
    pub fn active_profile(&self) -> MiniPlayerThemeProfile {
        self.profiles
            .get(&self.active_style_id)
            .cloned()
            .unwrap_or_else(|| MiniPlayerThemeProfile::built_in(&self.active_style_id))
    }

    pub fn active_profile_mut(&mut self) -> &mut MiniPlayerThemeProfile {
        let key = self.active_style_id.clone();
        self.profiles
            .entry(key.clone())
            .or_insert_with(|| MiniPlayerThemeProfile::built_in(&key))
    }

    pub fn normalized(mut self) -> Self {
        self.window_width = self
            .window_width
            .clamp(MINI_PLAYER_MIN_WIDTH, MINI_PLAYER_MAX_WIDTH);
        self.window_height = self
            .window_height
            .clamp(MINI_PLAYER_MIN_HEIGHT, MINI_PLAYER_MAX_HEIGHT);
        for style_id in [DEFAULT_MINI_PLAYER_STYLE_ID, PORCELAIN_MINI_PLAYER_STYLE_ID] {
            self.profiles
                .entry(style_id.into())
                .or_insert_with(|| MiniPlayerThemeProfile::built_in(style_id));
        }
        let entries: Vec<(String, MiniPlayerThemeProfile)> = self
            .profiles
            .into_iter()
            .map(|(k, v)| (k, v.normalized()))
            .collect();
        self.profiles = entries.into_iter().collect();
        if !self.profiles.contains_key(&self.active_style_id) {
            self.active_style_id = DEFAULT_MINI_PLAYER_STYLE_ID.into();
        }
        self
    }

    pub fn resolve_bounds(&self, work_area: LogicalRect) -> LogicalRect {
        let width = self
            .window_width
            .clamp(MINI_PLAYER_MIN_WIDTH, MINI_PLAYER_MAX_WIDTH);
        let height = self
            .window_height
            .clamp(MINI_PLAYER_MIN_HEIGHT, MINI_PLAYER_MAX_HEIGHT);
        let raw = if self.window_x == -1 && self.window_y == -1 {
            LogicalRect::new(
                work_area.x + work_area.width - width - MINI_PLAYER_DEFAULT_CORNER_GAP_PX,
                work_area.y + work_area.height - height - MINI_PLAYER_DEFAULT_CORNER_GAP_PX,
                width,
                height,
            )
        } else {
            LogicalRect::new(self.window_x, self.window_y, width, height)
        };
        clamp_mini_player_bounds_to_work_area(raw, work_area)
    }
}

/// Finds the preset closest in log-aspect space (`nearestMiniPlayerSizePreset`).
pub fn nearest_mini_player_size_preset(width: i32, height: i32) -> MiniPlayerSizePreset {
    let w = f64::from(width.max(1));
    let h = f64::from(height.max(1));
    let mut best = MINI_PLAYER_SIZE_PRESETS[0];
    let mut best_dist = f64::INFINITY;
    for preset in MINI_PLAYER_SIZE_PRESETS {
        let dist =
            (f64::from(preset.width) / w).ln().abs() + (f64::from(preset.height) / h).ln().abs();
        if dist < best_dist {
            best = preset;
            best_dist = dist;
        }
    }
    best
}

/// Returns the next preset in the cycle (`strip -> card -> stage -> poster -> strip`).
pub fn next_mini_player_size_preset(width: i32, height: i32) -> MiniPlayerSizePreset {
    let nearest = nearest_mini_player_size_preset(width, height);
    let idx = MINI_PLAYER_SIZE_PRESETS
        .iter()
        .position(|p| p.id == nearest.id)
        .unwrap_or(0);
    MINI_PLAYER_SIZE_PRESETS[(idx + 1) % MINI_PLAYER_SIZE_PRESETS.len()]
}

/// Clamps Mini Player dimensions (`300..=900 × 88..=520`) and origin inside `work_area`.
pub fn clamp_mini_player_bounds_to_work_area(
    bounds: LogicalRect,
    work_area: LogicalRect,
) -> LogicalRect {
    let max_w = work_area.width.clamp(1, MINI_PLAYER_MAX_WIDTH);
    let max_h = work_area.height.clamp(1, MINI_PLAYER_MAX_HEIGHT);
    let min_w = MINI_PLAYER_MIN_WIDTH.min(max_w);
    let min_h = MINI_PLAYER_MIN_HEIGHT.min(max_h);
    let width = bounds.width.clamp(min_w, max_w);
    let height = bounds.height.clamp(min_h, max_h);
    let max_x = (work_area.x + work_area.width - width).max(work_area.x);
    let max_y = (work_area.y + work_area.height - height).max(work_area.y);
    LogicalRect::new(
        bounds.x.clamp(work_area.x, max_x),
        bounds.y.clamp(work_area.y, max_y),
        width,
        height,
    )
}

/// Resizes Mini Player keeping its nearest display corner anchored (`resizeMiniPlayerBounds`).
pub fn resize_mini_player_bounds(
    current: LogicalRect,
    new_width: i32,
    new_height: i32,
    work_area: LogicalRect,
) -> LogicalRect {
    let sized = clamp_mini_player_bounds_to_work_area(
        LogicalRect::new(current.x, current.y, new_width, new_height),
        work_area,
    );
    let anchor_right = f64::from(current.x) + f64::from(current.width) / 2.0
        > f64::from(work_area.x) + f64::from(work_area.width) / 2.0;
    let anchor_bottom = f64::from(current.y) + f64::from(current.height) / 2.0
        > f64::from(work_area.y) + f64::from(work_area.height) / 2.0;
    clamp_mini_player_bounds_to_work_area(
        LogicalRect::new(
            if anchor_right {
                current.x + current.width - sized.width
            } else {
                current.x
            },
            if anchor_bottom {
                current.y + current.height - sized.height
            } else {
                current.y
            },
            sized.width,
            sized.height,
        ),
        work_area,
    )
}

/// Detects Windows DIP rounding echoes within `4px` slack (`isMiniPlayerBoundsEcho`).
pub fn is_mini_player_bounds_echo(actual: LogicalRect, requested: LogicalRect) -> bool {
    (actual.x - requested.x).abs() <= MINI_PLAYER_BOUNDS_ECHO_SLACK_PX
        && (actual.y - requested.y).abs() <= MINI_PLAYER_BOUNDS_ECHO_SLACK_PX
        && (actual.width - requested.width).abs() <= MINI_PLAYER_BOUNDS_ECHO_SLACK_PX
        && (actual.height - requested.height).abs() <= MINI_PLAYER_BOUNDS_ECHO_SLACK_PX
}

fn resolve_landscape_layout(width: f32, height: f32) -> MiniPlayerResolvedLayout {
    if height < MINI_PLAYER_STANDARD_MIN_HEIGHT {
        MiniPlayerResolvedLayout::Compact
    } else if width >= MINI_PLAYER_WIDE_MIN_WIDTH && height >= MINI_PLAYER_WIDE_MIN_HEIGHT {
        MiniPlayerResolvedLayout::Wide
    } else {
        MiniPlayerResolvedLayout::Standard
    }
}

/// Resolves responsive layout form (`compact | standard | wide | poster`) matching `presentation.ts`.
pub fn resolve_mini_player_layout(
    width: f32,
    height: f32,
    preference: MiniPlayerLayoutPreference,
) -> MiniPlayerResolvedLayout {
    let can_use_poster = height >= MINI_PLAYER_POSTER_MIN_HEIGHT;
    let landscape = resolve_landscape_layout(width, height);
    match preference {
        MiniPlayerLayoutPreference::Compact => MiniPlayerResolvedLayout::Compact,
        MiniPlayerLayoutPreference::Standard => {
            if landscape == MiniPlayerResolvedLayout::Compact {
                MiniPlayerResolvedLayout::Compact
            } else {
                MiniPlayerResolvedLayout::Standard
            }
        }
        MiniPlayerLayoutPreference::Wide => landscape,
        MiniPlayerLayoutPreference::Poster => {
            if can_use_poster {
                MiniPlayerResolvedLayout::Poster
            } else {
                landscape
            }
        }
        MiniPlayerLayoutPreference::Auto => {
            if can_use_poster && height >= width * MINI_PLAYER_POSTER_ASPECT {
                MiniPlayerResolvedLayout::Poster
            } else {
                landscape
            }
        }
    }
}

/// Applies layout form responsiveness mask to user visibility toggles (`resolveMiniPlayerVisibility`).
pub fn resolve_mini_player_visibility(
    visibility: MiniPlayerVisibilitySettings,
    layout: MiniPlayerResolvedLayout,
) -> MiniPlayerVisibilitySettings {
    let mask = match layout {
        MiniPlayerResolvedLayout::Compact => MiniPlayerVisibilitySettings {
            artwork: true,
            album: false,
            equalizer: false,
            time: false,
            volume: false,
            play_mode: false,
            queue_position: false,
        },
        MiniPlayerResolvedLayout::Standard => MiniPlayerVisibilitySettings {
            artwork: true,
            album: true,
            equalizer: true,
            time: true,
            volume: true,
            play_mode: true,
            queue_position: false,
        },
        MiniPlayerResolvedLayout::Wide | MiniPlayerResolvedLayout::Poster => {
            MiniPlayerVisibilitySettings::default()
        }
    };
    MiniPlayerVisibilitySettings {
        artwork: visibility.artwork && mask.artwork,
        album: visibility.album && mask.album,
        equalizer: visibility.equalizer && mask.equalizer,
        time: visibility.time && mask.time,
        volume: visibility.volume && mask.volume,
        play_mode: visibility.play_mode && mask.play_mode,
        queue_position: visibility.queue_position && mask.queue_position,
    }
}

/// Estimates perceived surface color behind controls (`estimateMiniPlayerSurface`).
pub fn estimate_mini_player_surface(
    profile: &MiniPlayerThemeProfile,
    cover_surface_color: Option<&str>,
) -> String {
    let bg = &profile.background;
    if bg.kind == MiniPlayerBackgroundKind::Cover {
        return normalize_hex_color(cover_surface_color.unwrap_or("#0a0c10"), "#0a0c10");
    }
    let base = normalize_hex_color(&bg.fallback_color, "#11121d");
    let source = match bg.kind {
        MiniPlayerBackgroundKind::Solid => Some(bg.solid_color.clone()),
        MiniPlayerBackgroundKind::Gradient => {
            Some(mix_hex_colors(&bg.gradient_start, &bg.gradient_end, 0.5))
        }
        _ => None,
    };
    let lit = match source {
        Some(src) => scale_hex_color(
            &normalize_hex_color(&src, &base),
            f64::from(bg.brightness) / 100.0,
        ),
        None => base.clone(),
    };
    let with_source = mix_hex_colors(&base, &lit, (f64::from(bg.opacity) / 100.0).clamp(0.0, 1.0));
    mix_hex_colors(
        &with_source,
        &bg.overlay_color,
        (f64::from(bg.overlay_opacity) / 100.0).clamp(0.0, 1.0),
    )
}

/// Resolved Mini Player colors after applying WCAG 3:1 accent stepping and Rhine override.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMiniPlayerPalette {
    pub accent_hex: String,
    pub accent: Hsla,
    pub track_accent: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub hairline: Hsla,
    pub slider_track: Hsla,
    pub surface_bg: Hsla,
    pub border: Hsla,
    pub corner_radius: f32,
    pub border_width: f32,
    pub font_family: SharedString,
    pub glass_tone: MaterialTone,
}

impl ResolvedMiniPlayerPalette {
    /// Returns the solid sleeve surface foreground (`--mini-background-fallback`) for the
    /// inverted circular `.mini-play-button` icon (`#f4f5fb` light vs `#0a0c10` dark).
    pub fn inverted_play_icon_color(&self) -> Hsla {
        match self.glass_tone {
            MaterialTone::Light => css_to_hsla("#f4f5fb", 1.0),
            MaterialTone::Dark => css_to_hsla("#0a0c10", 1.0),
        }
    }
}

/// Resolves complete Mini Player colors & metrics with WCAG `3:1` accent contrast guarantee.
pub fn resolve_mini_player_palette(
    profile: &MiniPlayerThemeProfile,
    dominant_color: &str,
    cover_surface_color: Option<&str>,
    experience_theme: ExperienceWindowTheme,
) -> ResolvedMiniPlayerPalette {
    if let Some(rhine) = experience_theme.palette() {
        let ink = rhine.ink_hsla();
        return ResolvedMiniPlayerPalette {
            accent_hex: rhine.accent.to_string(),
            accent: rhine.accent_hsla(),
            track_accent: rhine.accent_hsla(),
            text: ink,
            muted: rhine.muted_hsla(),
            faint: ink.opacity(0.46),
            hairline: rhine.line_hsla(),
            slider_track: ink.opacity(0.17),
            surface_bg: rhine.panel_hsla(),
            border: rhine.line_hsla(),
            corner_radius: rhine.corner_radius_px,
            border_width: 1.0,
            font_family: "MiSans".into(),
            glass_tone: if experience_theme == ExperienceWindowTheme::Rhine {
                MaterialTone::Light
            } else {
                MaterialTone::Dark
            },
        };
    }

    let cover_mode = profile.background.kind == MiniPlayerBackgroundKind::Cover;
    let fallback_color = if cover_mode {
        normalize_hex_color(cover_surface_color.unwrap_or("#0a0c10"), "#0a0c10")
    } else {
        profile.background.fallback_color.clone()
    };
    let track_accent =
        if cover_mode || profile.appearance.accent_mode == MiniPlayerAccentMode::Track {
            normalize_hex_color(
                dominant_color,
                if cover_mode {
                    DEFAULT_DOMINANT_COLOR
                } else {
                    &profile.appearance.accent_color
                },
            )
        } else {
            profile.appearance.accent_color.clone()
        };
    let raw_accent = if !cover_mode && hex_chroma(&track_accent) < 40.0 {
        profile.appearance.accent_color.clone()
    } else {
        track_accent.clone()
    };
    let (auto_text, auto_muted) = readable_text_colors(&fallback_color);
    let (primary_hex, muted_hex) =
        if !cover_mode && profile.appearance.text_mode == MiniPlayerTextMode::Custom {
            (
                profile.appearance.primary_text_color.clone(),
                profile.appearance.muted_text_color.clone(),
            )
        } else {
            (auto_text, auto_muted)
        };
    let estimated_surface = estimate_mini_player_surface(profile, cover_surface_color);
    let wcag_accent_hex =
        ensure_wcag_accent_contrast(&raw_accent, &estimated_surface, &primary_hex, 3.0);

    let text = css_to_hsla(&primary_hex, 1.0);
    let muted = css_to_hsla(&muted_hex, 1.0);
    let tone = if estimated_surface.eq_ignore_ascii_case("#f4f5fb")
        || readable_text_colors(&estimated_surface).0 == "#1b2034"
    {
        MaterialTone::Light
    } else {
        MaterialTone::Dark
    };

    ResolvedMiniPlayerPalette {
        accent_hex: wcag_accent_hex.clone(),
        accent: css_to_hsla(&wcag_accent_hex, 1.0),
        track_accent: css_to_hsla(&track_accent, 1.0),
        text,
        muted,
        faint: text.opacity(0.46),
        hairline: text.opacity(0.12),
        slider_track: text.opacity(0.17),
        surface_bg: css_to_hsla(&fallback_color, profile.appearance.surface_opacity / 100.0),
        border: css_to_hsla(&profile.appearance.border_color, 1.0),
        corner_radius: profile.appearance.corner_radius,
        border_width: profile.appearance.border_width,
        font_family: normalize_font_family_stack(&profile.appearance.font_family).into(),
        glass_tone: tone,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MiniPlayerCustomizerTab {
    #[default]
    Theme,
    Background,
    Appearance,
    Layout,
}

pub struct MiniPlayerReceipt {
    pub current: MiniPlayerSettings,
    pub error: Option<String>,
}
pub type MiniImageImport = dyn Fn(&std::path::Path) -> Result<String, String> + Send + Sync;
pub type MiniImagePath = dyn Fn(&str) -> Option<std::path::PathBuf> + Send + Sync;
pub type MiniPlayerPersist =
    dyn Fn(&MiniPlayerSettings, &MiniPlayerSettings) -> MiniPlayerReceipt + Send + Sync;
#[derive(Clone, Default)]
pub struct MiniPlayerCallbacks {
    pub on_command: Option<MiniPlayerCommandCallback>,
    pub import_image: Option<Arc<MiniImageImport>>,
    pub resolve_image: Option<Arc<MiniImagePath>>,
    pub on_settings_changed: Option<Arc<dyn Fn(MiniPlayerSettings) + Send + Sync>>,
    pub persist: Option<Arc<MiniPlayerPersist>>,
    pub on_return_to_main: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_minimize: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_bounds_changed: Option<Arc<dyn Fn(LogicalRect) + Send + Sync>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiniKeyAction {
    Ignored,
    Handled,
    ClosedCustomizer(LogicalRect),
    ReturnToMain,
}

/// GPUI Mini Player companion window + right-docked `MiniPlayerCustomizer`.
pub struct MiniPlayerWindow {
    editor: EditorSession,
    pub(super) focus_handle: Option<gpui::FocusHandle>,
    seek_focus_handle: Option<gpui::FocusHandle>,
    volume_focus_handle: Option<gpui::FocusHandle>,
    pub state: MiniPlayerStateSnapshot,
    pub state_received_at_ms: u64,
    motion_mode: twilight_core::MotionPreference,
    equalizer_started:std::cell::Cell<Option<u64>>,
    equalizer_fade:Option<equalizer::Fade>,
    favorite_visual:favorite::State,
    metadata_swap:meta_swap::Swap,
    art_swap: art_swap::Switch<Option<gpui::ImageSource>>,
    pub work_area: LogicalRect,
    pub experience_theme: ExperienceWindowTheme,
    pub cover_surface_color: Option<String>,
    pub wallpaper_surface: Option<Arc<twilight_gpu_fx::MvVideoSurface>>,
    wallpaper_updated:Option<Instant>,
    pub customizer_open: bool,
    placement: Arc<std::sync::atomic::AtomicU64>,
    material: material::Cache,
    size_before_customizer: Option<(i32, i32)>,
    pub hovered: bool,
    keyboard_tools: bool,
    volume_hovered: bool,
    pub volume_hud_visible: bool,
    volume_hud_until: Option<Instant>,
    pub volume_before_mute: f64,
    pub progress_smoother: SmoothedValue,
    pub dragging: bool,
    drag_start: Option<(f32, f32, LogicalRect, bool)>,
    last_frame_instant: Instant,
    pub callbacks: MiniPlayerCallbacks,
    refresh_gate: FrameRefreshGate,
    #[cfg(target_os = "windows")]
    last_win32_topmost_taskbar: Option<(bool, bool)>,
}

impl std::ops::Deref for MiniPlayerWindow {
    type Target = EditorSession;
    fn deref(&self) -> &EditorSession {
        &self.editor
    }
}
impl std::ops::DerefMut for MiniPlayerWindow {
    fn deref_mut(&mut self) -> &mut EditorSession {
        &mut self.editor
    }
}
impl MiniPlayerWindow {
    pub fn new(
        settings: MiniPlayerSettings,
        work_area: LogicalRect,
        callbacks: MiniPlayerCallbacks,
    ) -> Self {
        Self {
            placement: Default::default(),
            material: Default::default(),
            editor: EditorSession::new(settings),
            focus_handle: None,
            seek_focus_handle: None,
            volume_focus_handle: None,
            state: MiniPlayerStateSnapshot::default(),
            state_received_at_ms: 0,
            motion_mode: twilight_core::MotionPreference::Full,
            equalizer_started:Default::default(),
            equalizer_fade:None,
            favorite_visual:Default::default(),
            metadata_swap:Default::default(),
            art_swap:Default::default(),
            work_area,
            experience_theme: ExperienceWindowTheme::Default,
            cover_surface_color: None,
            wallpaper_surface: None,
            wallpaper_updated:None,
            customizer_open: false,
            size_before_customizer: None,
            hovered: false,
            keyboard_tools: false,
            volume_hovered: false,
            volume_hud_visible: false,
            volume_hud_until: None,
            volume_before_mute: 0.6,
            progress_smoother: SmoothedValue::for_progress(0.0),
            dragging: false,
            drag_start: None,
            last_frame_instant: Instant::now(),
            callbacks,
            refresh_gate: FrameRefreshGate::default(),
            #[cfg(target_os = "windows")]
            last_win32_topmost_taskbar: None,
        }
    }

    pub fn update_wallpaper(&mut self,source:Option<&Arc<twilight_gpu_fx::MvVideoSurface>>)->bool{
        let Some(source)=source else{self.wallpaper_updated=None;return self.wallpaper_surface.take().is_some()};
        if self.wallpaper_updated.is_some_and(|last|last.elapsed()<Duration::from_millis(33)){return false}
        self.wallpaper_surface.get_or_insert_with(||Arc::new(twilight_gpu_fx::MvVideoSurface::new(twilight_gpu_fx::MvDisplayMode::Wallpaper))).mirror_wallpaper_for_mini(source);
        self.wallpaper_updated=Some(Instant::now());true
    }
    pub fn window_options(settings: &MiniPlayerSettings, work_area: LogicalRect) -> WindowOptions {
        let bounds = settings.resolve_bounds(work_area);
        companion_popup_window_options(
            bounds,
            true,
            Some((MINI_PLAYER_MIN_WIDTH as f32, MINI_PLAYER_MIN_HEIGHT as f32)),
            false,
            true,
            "mini-player",
        )
    }

    pub fn set_state(&mut self, next: MiniPlayerStateSnapshot, now_ms: u64) {
        if self.state.is_playing!=next.is_playing {self.equalizer_started.set(None);}
        if self.state.track.as_ref().map(|t|&t.id)!=next.track.as_ref().map(|t|&t.id) {self.favorite_visual=Default::default();}
        self.state = next.normalized();
        self.state_received_at_ms = now_ms;
        if self.state.volume > 0.01 {
            self.volume_before_mute = self.state.volume;
        }
        let pct = self.raw_progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
    }

    /// Uses the same global preference and OS reduction as the main window.
    pub fn set_motion_preference(&mut self, preference: twilight_core::MotionPreference, os_prefers_reduced: bool) -> bool {
        let mode = preference.resolve(os_prefers_reduced);
        if mode == self.motion_mode {
            return false;
        }
        self.equalizer_started.set(None);
        self.motion_mode = mode;
        true
    }

    /// MiniPlayer.css removes the paused artwork transform in reduced and off tiers.
    pub fn artwork_scale(&self) -> f32 {
        if !self.state.is_playing && self.motion_mode == twilight_core::MotionPreference::Full { 0.93 } else { 1.0 }
    }

    fn equalizer_heights(&self, now_ms: u64) -> [f32; 3] {
        if self.state.is_playing && self.motion_mode == twilight_core::MotionPreference::Full {
            let start=self.equalizer_started.get().unwrap_or(now_ms);self.equalizer_started.set(Some(start));
            equalizer::sample(now_ms.saturating_sub(start) as f32)
        }else{self.equalizer_started.set(None);equalizer::PAUSED}
    }

    pub fn raw_progress_percent(&self, now_ms: u64) -> f64 {
        if self.state.duration <= 0.0 {
            return 0.0;
        }
        let t = self
            .state
            .estimate_playback_time(now_ms, self.state_received_at_ms);
        ((t / self.state.duration) * 100.0).clamp(0.0, 100.0)
    }

    pub fn toggle_remaining_time(&mut self) {
        self.settings.show_remaining = !self.settings.show_remaining;
        self.emit_settings_changed();
    }

    /// Toggles the right-docked `MiniPlayerCustomizer`, corner-anchoring resize to `>= 520×340`
    /// while open and restoring the pre-customizer window size when closed.
    pub fn set_customizer_open(&mut self, open: bool) -> LogicalRect {
        if self.customizer_open == open {
            return self.settings.resolve_bounds(self.work_area);
        }
        let current = self.settings.resolve_bounds(self.work_area);
        if open {
            let before = self.settings.clone();
            let target = resize_mini_player_bounds(
                current,
                current.width.max(CUSTOMIZER_MIN_WIDTH),
                current.height.max(CUSTOMIZER_MIN_HEIGHT),
                self.work_area,
            );
            self.apply_bounds(target);
            if self.save_error.is_none() {
                self.undo_settings = Some(before);
                self.size_before_customizer = Some((current.width, current.height));
                self.customizer_open = true;
                self.customizer_tab = MiniPlayerCustomizerTab::Theme;
                self.editor_epoch += 1;
            }
        } else {
            let (w, h) = self
                .size_before_customizer
                .unwrap_or((current.width, current.height));
            let target = resize_mini_player_bounds(current, w, h, self.work_area);
            self.apply_bounds(target);
            if self.save_error.is_none() {
                self.end_editor();
            }
        }
        self.settings.resolve_bounds(self.work_area)
    }
    fn end_editor(&mut self) {
        self.customizer_open = false;
        self.size_before_customizer = None;
        self.undo_settings = None;
        self.editor_epoch += 1;
        self.editor_busy = false;
    }
    /// Applies mouse-wheel `±5%` volume adjustment and arms the `1100ms` Volume HUD.
    pub fn handle_volume_wheel(&mut self, delta_steps: f64, now: Instant) {
        let step = if delta_steps > 0.0 {
            MINI_PLAYER_VOLUME_STEP
        } else if delta_steps < 0.0 {
            -MINI_PLAYER_VOLUME_STEP
        } else {
            return;
        };
        self.adjust_volume(step, now);
    }

    pub fn adjust_volume(&mut self, delta: f64, now: Instant) {
        let next_vol = ((self.state.volume + delta).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.state.volume = next_vol;
        if next_vol > 0.01 {
            self.volume_before_mute = next_vol;
        }
        self.volume_hud_visible = true;
        self.volume_hud_until = Some(now + Duration::from_millis(MINI_PLAYER_VOLUME_HUD_MS));
        self.emit_command(MiniPlayerCommand::SetVolume { value: next_vol });
    }

    pub fn toggle_mute(&mut self, show_hud: bool, now: Instant) {
        let next_vol = if self.state.volume > 0.001 {
            self.volume_before_mute = self.state.volume;
            0.0
        } else if self.volume_before_mute > 0.001 {
            self.volume_before_mute
        } else {
            0.6
        };
        let next_vol = ((next_vol.clamp(0.0, 1.0)) * 100.0).round() / 100.0;
        self.state.volume = next_vol;
        if show_hud {
            self.volume_hud_visible = true;
            self.volume_hud_until = Some(now + Duration::from_millis(MINI_PLAYER_VOLUME_HUD_MS));
        }
        self.emit_command(MiniPlayerCommand::SetVolume { value: next_vol });
    }

    pub fn seek_by(&mut self, delta_seconds: f64, now_ms: u64) {
        let base = self
            .state
            .estimate_playback_time(now_ms, self.state_received_at_ms);
        self.seek_to(base + delta_seconds, now_ms);
    }

    fn seek_to(&mut self, value: f64, now_ms: u64) {
        if self.state.track.is_none() || !value.is_finite() {
            return;
        }
        let upper = if self.state.duration > 0.0 { self.state.duration } else { value.max(0.0) };
        let t = value.clamp(0.0, upper);
        self.state.current_time = t;
        self.state.captured_at_ms = Some(now_ms);
        self.state_received_at_ms = now_ms;
        let pct = self.raw_progress_percent(now_ms);
        self.progress_smoother.snap_to(pct);
        self.emit_command(MiniPlayerCommand::Seek { value: t });
    }

    pub fn toggle_play(&mut self) {
        if self.state.track.is_some() && !self.state.is_loading {
            self.emit_command(MiniPlayerCommand::TogglePlay);
        }
    }

    pub fn toggle_favorite(&mut self) {
        if self.state.favorite_available && !self.state.favorite_loading {
            self.state.favorite_liked = !self.state.favorite_liked;
            self.emit_command(MiniPlayerCommand::ToggleFavorite);
        }
    }

    pub fn handle_shortcut_key(
        &mut self,
        key: &str,
        modifiers: &gpui::Modifiers,
        is_held: bool,
        now: Instant,
        now_ms: u64,
    ) -> MiniKeyAction {
        if key == "escape" && !is_held {
            if self.customizer_open {
                let bounds = self.set_customizer_open(false);
                return MiniKeyAction::ClosedCustomizer(bounds);
            }
            return MiniKeyAction::ReturnToMain;
        }
        if self.customizer_open {
            return MiniKeyAction::Ignored;
        }
        let ctrl_or_meta = modifiers.control || modifiers.platform;
        if key == "space"
            && !ctrl_or_meta
            && !modifiers.alt
            && !modifiers.shift
            && !is_held
        {
            self.toggle_play();
            return MiniKeyAction::Handled;
        }
        if key == "left" && !modifiers.alt {
            if ctrl_or_meta {
                if self.state.track.is_some() {
                    self.emit_command(MiniPlayerCommand::Previous);
                }
            } else {
                self.seek_by(-5.0, now_ms);
            }
            return MiniKeyAction::Handled;
        }
        if key == "right" && !modifiers.alt {
            if ctrl_or_meta {
                if self.state.track.is_some() {
                    self.emit_command(MiniPlayerCommand::Next);
                }
            } else {
                self.seek_by(5.0, now_ms);
            }
            return MiniKeyAction::Handled;
        }
        if key == "up" && !ctrl_or_meta && !modifiers.alt {
            self.adjust_volume(MINI_PLAYER_VOLUME_STEP, now);
            return MiniKeyAction::Handled;
        }
        if key == "down" && !ctrl_or_meta && !modifiers.alt {
            self.adjust_volume(-MINI_PLAYER_VOLUME_STEP, now);
            return MiniKeyAction::Handled;
        }
        if key.eq_ignore_ascii_case("m") && !ctrl_or_meta && !modifiers.alt && !is_held {
            self.toggle_mute(true, now);
            return MiniKeyAction::Handled;
        }
        if key.eq_ignore_ascii_case("l") && !ctrl_or_meta && !modifiers.alt && !is_held {
            self.toggle_favorite();
            return MiniKeyAction::Handled;
        }
        MiniKeyAction::Ignored
    }

    /// Advances smooth progress (`tau=160ms`) and volume HUD timeout (`1100ms`).
    pub fn step_animations(&mut self, now: Instant, now_ms: u64) -> bool {
        let dt_ms = now
            .duration_since(self.last_frame_instant)
            .as_secs_f64()
            .clamp(0.0, 0.25)
            * 1000.0;
        self.last_frame_instant = now;

        if self.volume_hud_visible
            && let Some(until) = self.volume_hud_until
            && now >= until
        {
            self.volume_hud_visible = false;
            self.volume_hud_until = None;
        }

        let target = self.raw_progress_percent(now_ms);
        self.progress_smoother.set_target(target, true);
        let progress_active = self.progress_smoother.step(dt_ms, true);
        progress_active || self.volume_hud_visible || self.state.is_playing
    }

    /// Cycles through `strip (360×88) -> card (440×184) -> stage (640×260) -> poster (300×480)`.
    pub fn cycle_size_preset(&mut self) -> LogicalRect {
        let current = self.settings.resolve_bounds(self.work_area);
        let next = next_mini_player_size_preset(current.width, current.height);
        let resized = resize_mini_player_bounds(current, next.width, next.height, self.work_area);
        self.settings.active_profile_mut().layout_preference = MiniPlayerLayoutPreference::Auto;
        self.apply_bounds(resized);
        self.settings.resolve_bounds(self.work_area)
    }

    pub fn undo_customization(&mut self) {
        if let Some(prev) = self.undo_settings.clone() {
            self.settings = prev.normalized();
            self.emit_settings_changed();
            if self.save_error.is_none() {
                self.end_editor();
            }
        }
    }

    pub fn reset_active_profile(&mut self) {
        let style_id = self.settings.active_style_id.clone();
        self.settings.profiles.insert(
            style_id.clone(),
            MiniPlayerThemeProfile::built_in(&style_id),
        );
        self.emit_settings_changed();
    }

    /// A drag is measured in screen coordinates. Client coordinates change under the pointer as
    /// the window moves, and GPUI's cached bounds can lag a Win32 move notification by a frame.
    fn drag_sample(window: &Window, local: gpui::Point<Pixels>) -> (f32, f32, LogicalRect) {
        #[cfg(windows)]
        if let Some(h) = extract_win32_hwnd(window) {
            use windows::Win32::{
                Foundation::{POINT, RECT},
                Graphics::Gdi::ClientToScreen,
                UI::WindowsAndMessaging::GetClientRect,
            };
            let mut origin = POINT::default();
            let mut client = RECT::default();
            unsafe {
                if ClientToScreen(h, &mut origin).as_bool() && GetClientRect(h, &mut client).is_ok()
                {
                    let dip = |p: i32| p as f32 / window.scale_factor();
                    return (
                        dip(origin.x) + local.x.as_f32(),
                        dip(origin.y) + local.y.as_f32(),
                        LogicalRect::new(
                            dip(origin.x).round() as i32,
                            dip(origin.y).round() as i32,
                            dip(client.right).round() as i32,
                            dip(client.bottom).round() as i32,
                        ),
                    );
                }
            }
        }
        let b = window.bounds();
        (
            f32::from(b.origin.x + local.x),
            f32::from(b.origin.y + local.y),
            LogicalRect::new(
                b.left().as_f32().round() as i32,
                b.top().as_f32().round() as i32,
                b.size.width.as_f32().round() as i32,
                b.size.height.as_f32().round() as i32,
            ),
        )
    }
    fn update_window_drag(&mut self, local: gpui::Point<Pixels>, window: &Window, cx: &gpui::App) {
        if !self.dragging {
            return;
        }
        let Some((ox, oy, rect, moved)) = &mut self.drag_start else {
            return;
        };
        let (x, y, _) = Self::drag_sample(window, local);
        let (dx, dy) = (x - *ox, y - *oy);
        if !*moved && dx.hypot(dy) < MINI_PLAYER_DRAG_THRESHOLD_PX {
            return;
        }
        *moved = true;
        let target = clamp_mini_player_bounds_to_work_area(
            LogicalRect::new(
                rect.x + dx.round() as i32,
                rect.y + dy.round() as i32,
                rect.width,
                rect.height,
            ),
            self.work_area,
        );
        self.place_bounds(target, window, cx);
        self.settings.window_x = target.x;
        self.settings.window_y = target.y;
    }
    fn finish_window_drag(&mut self) -> bool {
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        if let Some((_, _, _, true)) = self.drag_start.take() {
            let b = self.settings.resolve_bounds(self.work_area);
            self.apply_bounds(b);
        } else {
            self.drag_start = None;
        }
        true
    }

    fn place_bounds(&self, r: LogicalRect, window: &Window, cx: &gpui::App) {
        #[cfg(windows)]
        if let Some(hwnd) = extract_win32_hwnd(window) {
            use std::sync::atomic::Ordering;
            use windows::Win32::{
                Foundation::{POINT, RECT},
                Graphics::Gdi::ClientToScreen,
                UI::WindowsAndMessaging::{GetClientRect, GetWindowRect},
            };
            let revision = self.placement.fetch_add(1, Ordering::Relaxed) + 1;
            let life = Arc::downgrade(&self.placement);
            let d = window.scale_factor();
            let raw = hwnd.0 as isize;
            // Win32 sends synchronous resize callbacks. Run outside GPUI's current view update.
            cx.foreground_executor()
                .spawn(async move {
                    if !life
                        .upgrade()
                        .is_some_and(|token| token.load(Ordering::Relaxed) == revision)
                    {
                        return;
                    }
                    let h = windows::Win32::Foundation::HWND(raw as _);
                    let mut outer = RECT::default();
                    let mut client = RECT::default();
                    let mut origin = POINT::default();
                    unsafe {
                        if GetWindowRect(h, &mut outer).is_err()
                            || GetClientRect(h, &mut client).is_err()
                            || !ClientToScreen(h, &mut origin).as_bool()
                        {
                            return;
                        }
                    }
                    let px = |n: i32| (n as f32 * d).round() as i32;
                    let rect = LogicalRect::new(
                        px(r.x) + outer.left - origin.x,
                        px(r.y) + outer.top - origin.y,
                        px(r.width) + outer.right - outer.left - client.right,
                        px(r.height) + outer.bottom - outer.top - client.bottom,
                    );
                    if let Err(e) = move_win32_window(h, rect) {
                        tracing::warn!(%e,"could not place mini player");
                    }
                })
                .detach();
        }
    }
    fn apply_bounds(&mut self, rect: LogicalRect) {
        self.settings.window_x = rect.x;
        self.settings.window_y = rect.y;
        self.settings.window_width = rect.width;
        self.settings.window_height = rect.height;
        self.emit_settings_changed();
        if let Some(cb) = &self.callbacks.on_bounds_changed {
            cb(rect);
        }
    }

    fn emit_command(&self, cmd: MiniPlayerCommand) {
        if let Some(cb) = &self.callbacks.on_command {
            cb(cmd);
        }
    }

    fn emit_settings_changed(&mut self) {
        self.editor.commit(&self.callbacks);
    }
    pub fn accept_shared_preferences(&mut self, settings: &MiniPlayerSettings) {
        if !self.dragging {
            self.editor.accept(settings);
        }
    }
    #[cfg(target_os = "windows")]
    fn sync_win32_window(&mut self, window: &Window) {
        let Some(hwnd) = extract_win32_hwnd(window) else {
            return;
        };
        let desired = (self.settings.always_on_top, self.settings.show_in_taskbar);
        if self.last_win32_topmost_taskbar != Some(desired) {
            let _ = apply_win32_topmost_and_taskbar(hwnd, desired.0, desired.1);
            self.last_win32_topmost_taskbar = Some(desired);
        }
    }
}

impl Render for MiniPlayerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_handle.is_none() {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.focus_handle = Some(focus);
            self.seek_focus_handle = Some(cx.focus_handle());
            self.volume_focus_handle = Some(cx.focus_handle());
        }
        #[cfg(target_os = "windows")]
        self.sync_win32_window(window);

        let now = Instant::now();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if self.step_animations(now, now_ms) {
            schedule_gpui_refresh_tick(
                &self.refresh_gate,
                Duration::from_millis(16),
                cx,
                |this, _window, _cx| {
                    let ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    this.step_animations(Instant::now(), ms);
                },
                window,
            );
        }

        let bounds: Bounds<Pixels> = window.bounds();
        let view_w = f32::from(bounds.size.width).max(MINI_PLAYER_MIN_WIDTH as f32);
        let view_h = f32::from(bounds.size.height).max(MINI_PLAYER_MIN_HEIGHT as f32);
        let editor_width = if view_w < 460. || view_h < 170. {
            view_w
        } else {
            (view_w * 0.72).clamp(280., 340.)
        };
        let preview_w = if self.customizer_open {
            (view_w - editor_width).max(0.)
        } else {
            view_w
        };
        let locale = resolve_window_locale(cx, self.state.locale);
        let profile = self.settings.active_profile();
        self.prepare_material(&profile, view_w, view_h, locale, window, cx);
        let layout = resolve_mini_player_layout(view_w, view_h, profile.layout_preference);
        let vis = resolve_mini_player_visibility(profile.visibility, layout);
        let pal = resolve_mini_player_palette(
            &profile,
            &self.state.dominant_color,
            self.material
                .average
                .as_deref()
                .or(self.cover_surface_color.as_deref()),
            self.experience_theme,
        );

        let is_compact = layout == MiniPlayerResolvedLayout::Compact;
        let is_standard = layout == MiniPlayerResolvedLayout::Standard;
        let is_wide = layout == MiniPlayerResolvedLayout::Wide;
        let is_poster = layout == MiniPlayerResolvedLayout::Poster;
        let has_track = self.state.track.is_some();
        let rhine = self.experience_theme.is_active();
        let show_side_controls = !is_compact && !(is_standard && preview_w < 400.0);
        let show_time_labels = vis.time && !(is_standard && preview_w < 400.0);
        let show_kicker = !is_compact && !(is_standard && view_h <= 172.0);
        let pad_px = match layout {
            MiniPlayerResolvedLayout::Compact => 10.0,
            MiniPlayerResolvedLayout::Standard => 14.0,
            MiniPlayerResolvedLayout::Wide => 18.0,
            MiniPlayerResolvedLayout::Poster => 16.0,
        };
        let play_size_px = match layout {
            MiniPlayerResolvedLayout::Compact => 36.0,
            MiniPlayerResolvedLayout::Standard => 42.0,
            MiniPlayerResolvedLayout::Wide => 50.0,
            MiniPlayerResolvedLayout::Poster => 46.0,
        };
        let transport_btn_px = match layout {
            MiniPlayerResolvedLayout::Compact => 30.0,
            MiniPlayerResolvedLayout::Wide => 38.0,
            _ => 34.0,
        };
        let transport_icon_px = match layout {
            MiniPlayerResolvedLayout::Compact => 15.0,
            MiniPlayerResolvedLayout::Wide => 18.0,
            _ => 16.0,
        };
        let art_size_px = match layout {
            MiniPlayerResolvedLayout::Compact => (view_h - pad_px * 2.0).clamp(36.0, 68.0),
            MiniPlayerResolvedLayout::Poster => (preview_w - pad_px * 2.0)
                .min(view_h - pad_px * 2.0 - 190.)
                .max(0.),
            MiniPlayerResolvedLayout::Standard => {
                (view_h - pad_px * 2.0).min(preview_w * 0.42).max(52.0)
            }
            MiniPlayerResolvedLayout::Wide => {
                (view_h - pad_px * 2.0).min(preview_w * 0.42).max(52.0)
            }
        };
        let art_radius = if rhine {
            1.0
        } else {
            (pal.corner_radius - pad_px * 0.8).max(6.0)
        };
        let scaled_art = art_size_px * self.artwork_scale();

        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| l(locale, "此刻安静", "Quiet for now").into());
        let artist = self
            .state
            .track
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| {
                l(
                    locale,
                    "在主窗口挑一首歌开始",
                    "Pick a song in the main window to start",
                )
                .into()
            });
        let next_meta=meta_swap::Meta{key:self.state.track.as_ref().map(|v|v.id.clone()),title,artist,available:self.state.favorite_available,liked:self.state.favorite_liked,busy:self.state.favorite_loading};
        let (shown_meta,meta_alpha,meta_y,animating_meta,mounted_meta)=self.metadata_swap.sample(next_meta,meta_swap::clock(cx),self.motion_mode);
        if mounted_meta {self.favorite_visual=Default::default();}
        if animating_meta && window.is_visible(){window.request_animation_frame();}
        #[cfg(feature="visual-tests")]
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("mini-meta-swap".into(),serde_json::json!({"key":shown_meta.key,"alpha":meta_alpha,"dy":meta_y}).to_string());
        }
        let title=&shown_meta.title; let artist=&shown_meta.artist;

        let album = self
            .state
            .track
            .as_ref()
            .map(|t| t.album.trim().to_string())
            .unwrap_or_default();
        let quality = self
            .state
            .track
            .as_ref()
            .map(|t| t.quality_summary())
            .unwrap_or_default();
        let current_s = self
            .state
            .estimate_playback_time(now_ms, self.state_received_at_ms);
        let pct = self.progress_smoother.value();

        let cover_src = self
            .state
            .track
            .as_ref()
            .and_then(|t| t.cover.clone().or_else(|| t.cover_source.clone()));
        let dark_art=twilight_ui::ActiveThemeState::for_window(window,cx).is_some_and(|t|t.palette.is_dark);
        let track_id=self.state.track.as_ref().map(|t|t.id.as_str()).unwrap_or("empty");
        let key=self.art_swap.key(track_id,cover_src.as_deref());let image=self.art_swap.value(&key).unwrap_or_else(||cover_src.as_deref().map(twilight_ui::resolve_image_source));
        let (art_layers, art_moving)=self.art_swap.update(key,image,meta_swap::clock(cx),art_swap::Kind::Art,self.motion_mode);
        if art_moving && vis.artwork && window.is_visible(){window.request_animation_frame();}
        #[cfg(feature="visual-tests")]
        art_swap::record("mini-art-swap",&art_layers,art_moving,cx);
        let artwork = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("mp-artwork".into(), b, cx))
            .id("mp-artwork")
            .aria_label(l(locale, "专辑封面", "Album cover"))
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, _| {
                if e.click_count() == 2
                    && let Some(cb) = &this.callbacks.on_return_to_main
                {
                    cb()
                }
            }))
            .size(px(art_size_px))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(art_swap::artwork(
                art_layers.clone(),
                scaled_art,
                art_radius,
                &profile,dark_art,self.settings.active_style_id==PORCELAIN_MINI_PLAYER_STYLE_ID,
            ));

        let play_icon = if self.state.is_playing {
            ThemeIconSlot::PlaybackPause
        } else {
            ThemeIconSlot::PlaybackPlay
        };
        let vol_icon = if self.state.volume <= 0.001 {
            ThemeIconSlot::PlaybackMuted
        } else {
            ThemeIconSlot::PlaybackVolume
        };

        let pill_radius = if rhine { 2.0 } else { 999.0 };
        let soft_hover = pal.text.opacity(0.10);
        let icon_pill =
            |id: &'static str, slot: ThemeIconSlot, size_px: f32, icon_px: f32, fg: Hsla| {
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(id.into(), b, cx)
                    })
                    .id(id)
                    .size(px(size_px))
                    .rounded(px(pill_radius))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft_hover))
                    .child(ThemeIcon::new(slot).size(px(icon_px)).color(fg))
            };

        // Inverted sleeve play disc (`MiniPlayer.css:715-755`): solid `pal.text` with inverted
        // `pal.inverted_play_icon_color()` when loaded, outlined transparent disc when empty.
        let mut play_btn = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("mp-play".into(), b, cx))
            .id("mp-play")
            .aria_label(if self.state.is_playing { l(locale, "暂停", "Pause") } else { l(locale, "播放", "Play") })
            .aria_disabled(!has_track || self.state.is_loading)
            .size(px(play_size_px))
            .rounded(px(if rhine { 2.0 } else { play_size_px * 0.5 }))
            .flex()
            .items_center()
            .justify_center();
        if has_track {
            let play_bg = pal.text;
            let play_bg_hover = pal.text.opacity(0.92);
            let play_glyph_color = pal.inverted_play_icon_color();
            play_btn = play_btn
                .bg(play_bg)
                .when(!rhine, |button| button.shadow(vec![
                    BoxShadow { color:pal.accent.opacity(0.8), offset:point(px(0.),px(8.)), blur_radius:px(20.), spread_radius:px(-8.), inset:false },
                    BoxShadow { color:gpui::rgba(0x0000004d).into(), offset:point(px(0.),px(2.)), blur_radius:px(6.), spread_radius:px(-2.), inset:false },
                ]))
                .when(!self.state.is_loading, |button| button
                    .cursor_pointer()
                    .hover(move |s| s.bg(play_bg_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_play();
                        cx.notify();
                    })))
                .when(self.state.is_loading, |button| button.opacity(0.34))
                .child(if self.state.is_loading {
                    let spinner = gpui::svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="2.5" stroke-linecap="round" d="M12 3a9 9 0 1 1-9 9"/></svg>"#)
                        .size(px((play_size_px * 0.42).clamp(15.0, 21.0))).text_color(play_glyph_color);
                    if self.motion_mode == twilight_core::MotionPreference::Off { spinner.into_any_element() }
                    else { spinner.with_animation("mini-loading-spinner", gpui::Animation::new(Duration::from_secs(2)).repeat(), |icon, progress| {
                        icon.with_transformation(gpui::Transformation::rotate(gpui::radians(progress * std::f32::consts::TAU)))
                    }).into_any_element() }
                } else {
                    ThemeIcon::new(play_icon)
                        .size(px((play_size_px * 0.42).clamp(15.0, 21.0)))
                        .color(play_glyph_color).into_any_element()
                });
        } else {
            play_btn = play_btn
                .bg(Hsla::transparent_black())
                .border(px(1.5))
                .border_color(pal.text.opacity(0.32))
                .opacity(0.70)
                .child(
                    ThemeIcon::new(play_icon)
                        .size(px((play_size_px * 0.42).clamp(14.0, 21.0)))
                        .color(pal.muted),
                );
        }

        let right_controls = if show_side_controls && vis.volume && !is_compact {
            let vol_btn = icon_pill("mp-vol", vol_icon, 28.0, 15.0, pal.muted).on_click(
                cx.listener(move |this, _, _, cx| {
                    let next_vol = if this.state.volume <= 0.001 {
                        if this.volume_before_mute > 0.001 {
                            this.volume_before_mute
                        } else {
                            0.6
                        }
                    } else {
                        this.volume_before_mute = this.state.volume;
                        0.0
                    };
                    this.state.volume = next_vol;
                    if !is_wide {
                        this.volume_hud_visible = true;
                        this.volume_hud_until =
                            Some(Instant::now() + Duration::from_millis(MINI_PLAYER_VOLUME_HUD_MS));
                    }
                    this.emit_command(MiniPlayerCommand::SetVolume { value: next_vol });
                    cx.notify();
                }),
            );

            if is_wide {
                let weak_mp_vol = cx.entity().downgrade();
                div()
                    .id("mp-inline-volume")
                    .on_hover(cx.listener(|this, over, _, cx| {
                        this.volume_hovered = *over;
                        cx.notify()
                    }))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(self.volume_hovered, |d| {
                        d.child(
                            div().w(px(64.0)).child(
                                ThemedScrubBar::new(
                                    "mp-vol-scrub",
                                    self.state.volume * 100.0,
                                    pal.slider_track,
                                    pal.accent,
                                )
                                .heights(3.0, 4.0, 14.0)
                                .keyboard(l(locale, "播放器音量", "Player volume"), 1.0)
                                .track_focus(self.volume_focus_handle.as_ref().expect("mini volume focus initialized"))
                                .thumb(pal.text, 9.0)
                                .on_scrub(
                                    move |vol_pct, committed, _, app| {
                                        let _ = weak_mp_vol.update(app, |this, cx| {
                                            let v = (vol_pct / 100.0).clamp(0.0, 1.0);
                                            this.state.volume = v;
                                            if committed {
                                                this.emit_command(MiniPlayerCommand::SetVolume {
                                                    value: v,
                                                });
                                            }
                                            cx.notify();
                                        });
                                    },
                                ),
                            ),
                        )
                    })
                    .child(vol_btn)
                    .into_any_element()
            } else {
                vol_btn.into_any_element()
            }
        } else {
            div().into_any_element()
        };

        let mut prev_btn = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("mp-prev".into(), b, cx))
            .id("mp-prev")
            .aria_label(l(locale, "上一首", "Previous track"))
            .size(px(transport_btn_px))
            .rounded(px(pill_radius))
            .flex()
            .items_center()
            .justify_center()
            .child(
                ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                    .size(px(transport_icon_px))
                    .color(pal.text),
            );
        if has_track {
            prev_btn = prev_btn
                .cursor_pointer()
                .hover(move |s| s.bg(soft_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_command(MiniPlayerCommand::Previous);
                    cx.notify();
                }));
        } else {
            prev_btn = prev_btn.opacity(0.34);
        }

        let mut next_btn = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("mp-next".into(), b, cx))
            .id("mp-next")
            .aria_label(l(locale, "下一首", "Next track"))
            .size(px(transport_btn_px))
            .rounded(px(pill_radius))
            .flex()
            .items_center()
            .justify_center()
            .child(
                ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                    .size(px(transport_icon_px))
                    .color(pal.text),
            );
        if has_track {
            next_btn = next_btn
                .cursor_pointer()
                .hover(move |s| s.bg(soft_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_command(MiniPlayerCommand::Next);
                    cx.notify();
                }));
        } else {
            next_btn = next_btn.opacity(0.34);
        }

        let transport_row = {
            let mut row = div()
                .when(!is_compact, |d| d.w_full())
                .when(!is_compact, |d| d.h(px(if is_wide { 54.0 } else if is_poster { 50.0 } else { 46.0 })).flex_shrink_0())
                .when(is_compact, |d| d.flex_shrink_0())
                .flex()
                .items_center()
                .gap(px(6.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if show_side_controls {
                row = row
                    .justify_between()
                    .child(if vis.play_mode && !is_compact {
                        icon_pill(
                            "mp-mode",
                            self.state.play_mode.icon_slot(),
                            28.0,
                            15.0,
                            pal.muted,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.emit_command(MiniPlayerCommand::CyclePlayMode);
                            cx.notify();
                        }))
                        .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(if is_wide { 8.0 } else { 4.0 }))
                            .child(prev_btn)
                            .child(play_btn)
                            .child(next_btn),
                    )
                    .child(right_controls);
            } else {
                row = row.justify_center().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(if is_compact { 2.0 } else if is_wide { 8.0 } else { 4.0 }))
                        .child(prev_btn)
                        .child(play_btn)
                        .child(next_btn),
                );
            }
            row
        };

        let duration_for_scrub = if self.state.duration > 0.0 { self.state.duration } else { 1.0 };
        let weak_mp_scrub = cx.entity().downgrade();
        let scrub_fill = if profile.background.kind == MiniPlayerBackgroundKind::Cover && !rhine {
            hsla_from_rgb_u8(226, 238, 255, 0.90)
        } else {
            pal.accent
        };
        let scrub_track = if profile.background.kind == MiniPlayerBackgroundKind::Cover && !rhine {
            hsla_from_rgb_u8(255, 255, 255, 0.22)
        } else {
            pal.slider_track
        };
        let scrub_rail = div().on_children_prepainted(|b,_,cx| twilight_ui::audit::record("mp-seek".into(), b, cx)).flex_1().child(
            ThemedScrubBar::new("mp-scrub", pct, scrub_track, scrub_fill)
                .heights(if is_compact { 2.0 } else { 4.0 }, if is_compact { 4.0 } else { 6.0 }, if is_compact { 10.0 } else { 16.0 })
                .when(!is_compact, |rail| rail.thumb(pal.text, 12.0))
                .bottom_edge(is_compact)
                .keyboard(l(locale, "拖动播放进度", "Seek playback"), 10.0 / duration_for_scrub)
                .keyboard_value(current_s / duration_for_scrub * 100.0)
                .track_focus(self.seek_focus_handle.as_ref().expect("mini seek focus initialized"))
                .disabled(!has_track)
                .on_scrub(move |next_pct, _committed, _, app| {
                    let _ = weak_mp_scrub.update(app, |this, cx| {
                        let seek_s = ((next_pct / 100.0) * duration_for_scrub * 10.0).round() / 10.0;
                        let changed = (this.state.current_time - seek_s).abs() > 0.0001;
                        if changed {
                            let now_ms = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|elapsed| elapsed.as_millis() as u64)
                                .unwrap_or(0);
                            this.seek_to(seek_s, now_ms);
                        }
                        cx.notify();
                    });
                }),
        );

        let right_label = if self.settings.show_remaining && self.state.duration > 0.0 {
            format_remaining_mm_ss(current_s, self.state.duration)
        } else {
            format_time_mm_ss(self.state.duration)
        };
        let elapsed_label = format_time_mm_ss(current_s);
        let elapsed_el = || {
            div()
                .min_w(px(32.0)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD)
                .line_height(px(10.5)).text_color(pal.faint)
                .child(elapsed_label.clone())
        };
        let trailing_el = |label: String| {
            div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("mp-time-trailing".into(), b, cx)
                })
                .id("mp-time-trailing")
                .min_w(px(32.0)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD)
                .line_height(px(10.5)).text_color(pal.faint)
                .flex().justify_end()
                .cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_remaining_time();
                        cx.notify();
                    }))
                .child(label)
        };

        let progress_section = if !has_track {
            div().into_any_element()
        } else if is_compact {
            div().absolute().left(px(0.)).right(px(0.)).bottom(px(0.)).h(px(10.)).child(scrub_rail).into_any_element()
        } else if is_poster {
            let mut col = div()
                .w_full()
                .mt(px(6.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().w_full().flex().child(scrub_rail));
            if show_time_labels {
                col = col.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(elapsed_el())
                        .child(trailing_el(right_label)),
                );
            }
            col.into_any_element()
        } else {
            let mut row = div()
                .w_full()
                .h(px(24.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if show_time_labels {
                row = row.child(elapsed_el());
            }
            row = row.child(scrub_rail);
            if show_time_labels {
                row = row.child(trailing_el(right_label));
            }
            row.into_any_element()
        };

        // The source heart overhangs the text edge by 6px. Extend each clipping
        // box into the existing shell padding without widening the text lanes.
        let shows_favorite = !is_compact && shown_meta.available && !self.customizer_open;
        let mut info_col = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(shows_favorite, |d| d.mr(px(-6.)).pr(px(6.)))
            .flex()
            .flex_col()
            .justify_between()
            .when(!has_track, |d| d.justify_end())
            .gap(px(4.0));

        if !show_kicker || !has_track || !vis.equalizer {self.equalizer_started.set(None);self.equalizer_fade=None;}
        if show_kicker && has_track {
            let mut eq = div().h(px(10.0)).flex().items_end().gap(px(2.0));
            let bar_ratios = if vis.equalizer {self.equalizer_heights(now_ms)} else {equalizer::PAUSED};
            #[cfg(feature="visual-tests")]
            let bar_ratios=if self.state.is_playing && self.motion_mode==twilight_core::MotionPreference::Full {
                cx.try_global::<EqualizerCaptureTime>().map(|t|equalizer::sample(t.0)).unwrap_or(bar_ratios)
            }else{bar_ratios};
            let alpha=equalizer::Fade::sample(&mut self.equalizer_fade,self.state.is_playing,self.motion_mode==twilight_core::MotionPreference::Full,now_ms);
            if (alpha-if self.state.is_playing{1.}else{0.5}).abs()>0.001 && window.is_visible(){window.request_animation_frame();}
            let kicker_fg = pal.faint;
            for (i,ratio) in bar_ratios.into_iter().enumerate(){
                let color=pal.accent.opacity(alpha);
                // CSS transforms the ink of a full-height span around its bottom.
                // Changing the layout height instead rounds away fractional positions.
                eq=eq.child(gpui::canvas(move|b,_,cx|{
                    let h=px(10.*ratio);let ink=Bounds::new(point(b.left(),b.bottom()-h),gpui::size(b.size.width,h));
                    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){twilight_ui::audit::record(format!("mini-eq-ink-{i}"),vec![ink],cx);}
                    ink
                },move|_,ink,w,_|w.paint_quad(gpui::fill(ink,color).corner_radii(px(1.)))).w(px(2.)).h(px(10.)));
            }

            let queue =
                (vis.queue_position && self.state.queue_index >= 0 && self.state.queue_length > 0)
                    .then(|| {
                        format!(
                            "{} / {}",
                            self.state.queue_index + 1,
                            self.state.queue_length
                        )
                    });
            let kicker_text = [vis.album.then_some(album).filter(|s| !s.is_empty()), queue]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("  ·  ")
                .to_uppercase();
            let kicker = div()
                .w_full()
                .h(px(22.))
                .when(self.hovered && !is_poster, |d| d.opacity(0.))
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w_0()
                .overflow_hidden()
                .text_size(px(if is_wide { 11. } else { 10.5 }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(kicker_fg)
                .when(vis.equalizer, |d| d.child(eq))
                .when(!quality.label.is_empty(), |d| {
                    let mut badge = div()
                        .id("mp-quality")
                        .aria_label(quality.spec)
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(pal.text.opacity(0.24))
                        .px(px(6.))
                        .py(px(2.))
                        .text_size(px(9.5))
                        .line_height(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.muted);
                    if quality.is_hi_res {
                        badge = badge
                            .bg(pal.accent.opacity(0.13))
                            .border_color(pal.accent.opacity(0.52))
                            .text_color(pal.accent);
                    }
                    d.child(badge.child(quality.label))
                })
                .child(div().flex_1().min_w_0().truncate().child(kicker_text));
            info_col = info_col.child(kicker);
        }

        let (title_px, artist_px, body_gap_px) = if is_compact {
            (14.5, 12.0, 12.0)
        } else if is_wide {
            (25.0, 14.5, 22.0)
        } else {
            (19.0, 13.0, 16.0)
        };

        let track_key=shown_meta.key.as_deref().unwrap_or_default();
        let title_row = div().relative().top(px(meta_y)).opacity(meta_alpha)
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(if is_wide || is_poster {
                        let em = if !vis.artwork { (preview_w * 0.09).clamp(22., 30.) } else { title_px };
                        div().w_full().min_w_0().text_size(px(em)).line_height(px(em * 1.16))
                            .font_weight(FontWeight::BOLD).text_color(pal.text)
                            .text_ellipsis().line_clamp(if is_poster && !vis.artwork { 3 } else { 2 })
                            .child(title.clone()).into_any_element()
                    } else {
                        marquee::label("mini-title", &title, &track_key, title_px, 1.22, if is_compact { -0.01 } else { -0.015 },
                            FontWeight::BOLD, pal.text, self.motion_mode, window, cx)
                    })
                    .child(marquee::label("mini-artist", &artist, &track_key, artist_px, 1.35, 0.,
                        FontWeight::MEDIUM, pal.muted, self.motion_mode, window, cx)),
            )
            .child(if shows_favorite {
                self.favorite_button(is_wide,&pal,pill_radius,(shown_meta.liked,shown_meta.busy),window,cx)
            } else {
                self.favorite_visual=Default::default();
                div().into_any_element()
            });

        if !has_track && is_poster {
            info_col = info_col.child(
                div()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.muted)
                    .child("TWILIGHT ECHO"),
            );
        }
        info_col = info_col.child(title_row);

        let main_card = if self.customizer_open {
            let swatch = (preview_w - 48.).min(view_h - 48.).max(0.)
                * if self.state.is_playing { 1. } else { 0.93 };
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .when(swatch > 0. && vis.artwork, |d| {
                    d.child(art_swap::artwork(
                        art_layers.clone(),
                        swatch,
                        art_radius,
                        &profile,dark_art,self.settings.active_style_id==PORCELAIN_MINI_PLAYER_STYLE_ID,
                    ))
                })
        } else if is_compact {
            div()
                .relative()
                .flex_1()
                .h_full()
                .p(px(pad_px))
                .flex()
                .items_center()
                .gap(px(body_gap_px))
                .when(vis.artwork, |d| d.child(artwork))
                .child(info_col.when(self.hovered || self.volume_hud_visible, |d| d.opacity(0.)))
                .child(transport_row)
                .child(progress_section)
        } else if is_poster {
            div()
                .flex_1()
                .h_full()
                .p(px(pad_px))
                .px(px(if vis.artwork {
                    (preview_w - art_size_px) * 0.5
                } else {
                    pad_px
                }))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(4.0))
                .when(vis.artwork, |d| {
                    d.child(div().w_full().flex().justify_center().child(artwork))
                })
                .child(info_col.justify_end().gap(px(6.)).pt(px(10.)))
                .child(progress_section)
                .child(transport_row)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .h_full()
                .p(px(pad_px))
                .flex()
                .items_center()
                .gap(px(body_gap_px))
                .when(vis.artwork, |d| d.child(artwork))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .when(shows_favorite, |d| d.mr(px(-6.)).pr(px(6.)))
                        .h_full()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap(px(2.0))
                        .child(info_col)
                        .child(progress_section)
                        .child(transport_row),
                )
        };

        let surface_bg = div()
            .rounded(px(pal.corner_radius))
            .size_full()
            .relative()
            .bg(pal.surface_bg.opacity(1.))
            .when(!rhine && self.wallpaper_surface.is_none(), |d| {
                self.paint_material(d,pal.corner_radius,window,cx)
            });
        let surface_bg=surface_bg.when_some(self.wallpaper_surface.clone(),|d,wallpaper|{let surface:Arc<dyn gpui::CustomGpuSurface>=wallpaper;d.overflow_hidden().child(gpui::surface(surface).absolute().inset_0().size_full())});
        let mut shell_content = div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .child(main_card)
            .when(self.customizer_open, |d| {
                d.child(self.render_customizer_panel(editor_width, &pal, cx))
            });

        if (self.hovered || self.keyboard_tools || (!has_track && !is_compact))
            && !self.customizer_open && !(is_compact && self.volume_hud_visible)
        {
            let tool = |id: &'static str, label: &str, glyph: &str, on: bool| {
                let ink = if on { pal.accent } else { pal.muted };
                let icon = twilight_ui::icons::phosphor_glyph_svg(
                    glyph,
                    twilight_theme::ThemeIconFamily::Outline,
                )
                .map(|s| twilight_ui::icons::ui_svg_icon(s, px(14.), ink));
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(id.into(), b, cx)
                    })
                    .id(id)
                    .role(gpui::Role::Button)
                    .aria_label(label.to_owned())
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |e| e.border_1().border_color(ink))
                    .size(px(if is_compact {18.} else {21.}))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(on, |e| e.bg(pal.accent.opacity(0.13)))
                    .hover(move |e| e.bg(soft_hover))
                    .children(icon)
            };
            let toolbar = div()
                .absolute()
                .top(px(if is_compact { (view_h-22.)*0.5 } else { (pad_px - 2.).max(4.) }))
                .right(px(if is_compact {pad_px+body_gap_px+100.} else {pad_px}))
                .h(px(if is_compact {22.} else {26.}))
                .px(px(2.))
                .rounded(px(pill_radius))
                .child(
                    twilight_ui::BackdropBlur::new(
                        "mp-toolbar-blur",
                        px(profile.appearance.glass_blur),
                    )
                    .rounded_filter(px(pill_radius), 1.4),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(pill_radius))
                        .bg(pal.surface_bg.opacity(0.58))
                        .border_1()
                        .border_color(pal.hairline),
                )
                .flex()
                .items_center()
                .gap(px(1.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    tool(
                        "mp-cust-open",
                        l(locale, "自定义外观", "Customize appearance"),
                        "sliders-horizontal",
                        false,
                    )
                    .on_click(cx.listener(|this, _, win, cx| {
                        let r = this.set_customizer_open(true);
                        this.place_bounds(r, win, cx);
                        cx.notify()
                    })),
                )
                .child(
                    tool(
                        "mp-form-next",
                        l(locale, "切换形态", "Switch layout"),
                        "layout",
                        false,
                    )
                    .on_click(cx.listener(|this, _, win, cx| {
                        let r = this.cycle_size_preset();
                        this.place_bounds(r, win, cx);
                        cx.notify()
                    })),
                )
                .child(
                    tool(
                        "mp-pin",
                        if self.settings.always_on_top {
                            l(locale, "取消置顶", "Unpin window")
                        } else {
                            l(locale, "窗口置顶", "Pin on top")
                        },
                        "push-pin",
                        self.settings.always_on_top,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.always_on_top = !this.settings.always_on_top;
                        this.emit_settings_changed();
                        cx.notify()
                    })),
                )
                .when(!is_compact, |d| {
                    d.child(
                        tool(
                            "mp-lock",
                            if self.settings.position_locked {
                                l(locale, "解锁位置", "Unlock position")
                            } else {
                                l(locale, "锁定位置", "Lock position")
                            },
                            if self.settings.position_locked {
                                "lock-simple"
                            } else {
                                "lock-simple-open"
                            },
                            self.settings.position_locked,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.position_locked = !this.settings.position_locked;
                            this.emit_settings_changed();
                            cx.notify()
                        })),
                    )
                })
                .child(div().h(px(11.)).w(px(1.)).bg(pal.hairline))
                .child(
                    tool("mp-minimize", l(locale, "最小化", "Minimize"), "minus", false)
                        .on_click(cx.listener(|_, _, win, _| win.minimize_window())),
                )
                .child(
                    tool(
                        "mp-return-main",
                        l(locale, "返回完整播放器", "Return to full player"),
                        "arrows-out-simple",
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, _| {
                        if let Some(cb) = &this.callbacks.on_return_to_main {
                            cb()
                        }
                    })),
                );
            shell_content = shell_content.child(toolbar);
        }
        if !self.customizer_open
            && let Some(err) = &self.save_error
        {
            shell_content = shell_content.child(
                div()
                    .absolute()
                    .left(px(10.))
                    .bottom(px(5.))
                    .text_size(px(11.))
                    .text_color(pal.text)
                    .bg(pal.surface_bg)
                    .child(err.clone()),
            );
        }
        if self.volume_hud_visible {
            let hud_x = if is_compact {66.5+pad_px+if vis.artwork {art_size_px+body_gap_px} else {8.}} else if vis.artwork && (is_standard || is_wide) {
                pad_px + art_size_px * 0.5
            } else {
                preview_w * 0.5
            };
            let hud_y = if vis.artwork && is_poster {
                pad_px + art_size_px * 0.5
            } else {
                view_h * 0.5
            };
            shell_content = shell_content.child(
                div()
                    .absolute()
                    .top(px(hud_y - 16.0))
                    .left(px(hud_x - 66.5))
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded_full()
                    .child(
                        twilight_ui::BackdropBlur::new(
                            "mp-hud-blur",
                            px(profile.appearance.glass_blur),
                        )
                        .rounded_filter(px(999.), 1.4),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .bg(pal.surface_bg.opacity(0.86))
                            .border_1()
                            .border_color(pal.hairline),
                    )
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(ThemeIcon::new(vol_icon).size(px(15.)).color(pal.text))
                    .child(
                        div()
                            .w(px(56.0))
                            .h(px(4.0))
                            .rounded_full()
                            .bg(pal.slider_track)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(self.state.volume as f32))
                                    .bg(pal.text),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.muted)
                            .min_w(px(22.))
                            .text_right()
                            .child(format!("{}", (self.state.volume * 100.0).round() as i32)),
                    ),
            );
        }

        // Standalone transparent popup windows have no in-swapchain backdrop behind them;
        // disabling `LiquidGlassBox`'s in-swapchain Kawase capture avoids blurring GPUI's
        // Pass-0 opaque inner quads (such as the solid white play disc) onto themselves.
        let glass_box = LiquidGlassBox::new()
            .id("mini-player-glass")
            .enabled(false)
            .corner_radius(px(pal.corner_radius))
            .border_width(px(pal.border_width))
            .border_color(pal.border)
            .box_shadows(vec![])
            .fallback_bg(Hsla::transparent_black())
            .size_full()
            .child(surface_bg.relative().child(shell_content));

        div()
            .id("mini-player-root")
            .track_focus(self.focus_handle.as_ref().expect("mini focus initialized"))
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| {
                // As with the source range input, focused sliders handle their own arrow keys.
                if e.keystroke.key != "escape"
                    && [this.seek_focus_handle.as_ref(), this.volume_focus_handle.as_ref()]
                        .into_iter().flatten().any(|focus| focus.is_focused(w))
                {
                    return;
                }
                let now = Instant::now();
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                match this.handle_shortcut_key(
                    &e.keystroke.key,
                    &e.keystroke.modifiers,
                    e.is_held,
                    now,
                    ms,
                ) {
                    MiniKeyAction::Ignored => {}
                    MiniKeyAction::Handled => {
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    MiniKeyAction::ClosedCustomizer(r) => {
                        this.place_bounds(r, w, cx);
                        if !this.customizer_open
                            && let Some(focus) = &this.focus_handle
                        {
                            w.focus(focus, cx);
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                    MiniKeyAction::ReturnToMain => {
                        if let Some(cb) = &this.callbacks.on_return_to_main {
                            cb();
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }))
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| {
                if e.keystroke.key == "tab" {
                    this.keyboard_tools = true;
                    let backwards = e.keystroke.modifiers.shift;
                    w.on_next_frame(move |w, cx| {
                        if backwards {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    });
                    cx.notify();
                    cx.stop_propagation();
                    w.prevent_default()
                }
            }))
            .size_full()
            .font_family(pal.font_family)
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.hovered = *hovered;
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                let dy = f32::from(delta.y);
                if dy.abs() > 0.01 {
                    this.handle_volume_wheel(f64::from(dy.signum()), Instant::now());
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, _cx| {
                    if this.settings.position_locked {
                        return;
                    }
                    let (x, y, rect) = Self::drag_sample(window, event.position);
                    this.dragging = true;
                    this.drag_start = Some((x, y, rect, false));
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.update_window_drag(event.position, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, window, cx| {
                    this.update_window_drag(event.position, window, cx);
                    if this.finish_window_drag() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, window, cx| {
                    this.update_window_drag(event.position, window, cx);
                    if this.finish_window_drag() {
                        cx.notify();
                    }
                }),
            )
            .child(glass_box)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::theme_contrast_ratio;

    #[test]
    fn failed_geometry_restore_keeps_undo_available_for_retry() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let fail = Arc::new(AtomicBool::new(false));
        let fault = fail.clone();
        let callbacks = MiniPlayerCallbacks {
            persist: Some(Arc::new(move |base, next| {
                if fault.load(Ordering::Relaxed) {
                    MiniPlayerReceipt {
                        current: base.clone(),
                        error: Some("保存失败".into()),
                    }
                } else {
                    MiniPlayerReceipt {
                        current: next.clone(),
                        error: None,
                    }
                }
            })),
            ..Default::default()
        };
        let mut w = MiniPlayerWindow::new(
            MiniPlayerSettings::default(),
            LogicalRect::new(0, 0, 1600, 900),
            callbacks,
        );
        w.set_customizer_open(true);
        assert!(w.customizer_open);
        w.settings.active_style_id = "porcelain".into();
        w.emit_settings_changed();
        fail.store(true, Ordering::Relaxed);
        w.set_customizer_open(false);
        assert!(w.customizer_open && w.save_error.is_some());
        assert_eq!(w.settings.window_width, 520);
        w.undo_customization();
        assert_eq!(w.settings.active_style_id, "porcelain");
        fail.store(false, Ordering::Relaxed);
        w.undo_customization();
        assert!(!w.customizer_open);
        assert_eq!(w.settings.active_style_id, "aurora-glass");
        assert_eq!(
            (w.settings.window_width, w.settings.window_height),
            (440, 184)
        );
    }
    #[test]
    fn a_failed_form_write_keeps_the_previous_presentation_and_bounds() {
        let area = LogicalRect::new(0, 0, 1600, 900);
        let old = MiniPlayerSettings::default();
        let callbacks = MiniPlayerCallbacks {
            persist: Some(Arc::new(|base, _| MiniPlayerReceipt {
                current: base.clone(),
                error: Some("保存失败".into()),
            })),
            ..Default::default()
        };
        let mut w = MiniPlayerWindow::new(old.clone(), area, callbacks);
        let rect = w.cycle_size_preset();
        assert_eq!(rect, old.resolve_bounds(area));
        assert_eq!(w.settings, old.normalized());
        assert!(w.save_error.is_some());
    }
    #[test]
    fn portable_window_profile_reaches_the_companion_without_a_size_reset() {
        let mut v = twilight_core::onboarding::effective_mini(&Default::default());
        v["profiles"]["aurora-glass"]["layout"]["preference"] = serde_json::json!("poster");
        v["windowWidth"] = serde_json::json!(714);
        v["windowHeight"] = serde_json::json!(401);
        let native: MiniPlayerSettings = serde_json::from_value(v).unwrap();
        assert_eq!(native.window_width, 714);
        assert_eq!(native.window_height, 401);
        assert_eq!(
            native.profiles["aurora-glass"].layout_preference,
            MiniPlayerLayoutPreference::Poster
        );
        let wire = serde_json::to_value(native).unwrap();
        assert_eq!(
            wire["profiles"]["aurora-glass"]["layout"]["preference"],
            "poster"
        );
    }
    #[test]
    fn mini_player_forms_bounds_and_corner_resize() {
        let work = LogicalRect::new(0, 0, 1920, 1032);
        let defaults = MiniPlayerSettings::default();
        assert_eq!(defaults.window_width, 440);
        assert_eq!(defaults.window_height, 184);
        let placed = defaults.resolve_bounds(work);
        assert_eq!(placed.x, 1920 - 440 - 22);
        assert_eq!(placed.y, 1032 - 184 - 22);

        // 4 responsive container forms match exact dimensions/thresholds.
        assert_eq!(
            resolve_mini_player_layout(340.0, 88.0, MiniPlayerLayoutPreference::Auto),
            MiniPlayerResolvedLayout::Compact
        );
        assert_eq!(
            resolve_mini_player_layout(380.0, 180.0, MiniPlayerLayoutPreference::Auto),
            MiniPlayerResolvedLayout::Standard
        );
        assert_eq!(
            resolve_mini_player_layout(620.0, 250.0, MiniPlayerLayoutPreference::Auto),
            MiniPlayerResolvedLayout::Wide
        );
        assert_eq!(
            resolve_mini_player_layout(320.0, 450.0, MiniPlayerLayoutPreference::Auto),
            MiniPlayerResolvedLayout::Poster
        );

        // Bounds echo 4px slack check.
        assert!(is_mini_player_bounds_echo(
            LogicalRect::new(102, 203, 382, 179),
            LogicalRect::new(100, 200, 380, 180)
        ));
        assert!(!is_mini_player_bounds_echo(
            LogicalRect::new(110, 200, 380, 180),
            LogicalRect::new(100, 200, 380, 180)
        ));

        // Opening customizer on bottom-right expands to >= 520x340 keeping right/bottom anchored.
        let mut win = MiniPlayerWindow::new(defaults, work, MiniPlayerCallbacks::default());
        let expanded = win.set_customizer_open(true);
        assert_eq!(expanded.width, 520);
        assert_eq!(expanded.height, 340);
        assert_eq!(expanded.x + expanded.width, placed.x + placed.width);
        assert_eq!(expanded.y + expanded.height, placed.y + placed.height);
        let restored = win.set_customizer_open(false);
        assert_eq!(restored.width, 440);
        assert_eq!(restored.height, 184);

        // Drag state resets cleanly when pointer release happens inside or outside bounds.
        win.dragging = true;
        win.drag_start = Some((0.0, 0.0, restored, false));
        assert!(win.finish_window_drag());
        assert!(!win.dragging);
        assert!(win.drag_start.is_none());
    }

    #[test]
    fn mini_player_wcag_accent_contrast_wheel_and_styles() {
        let mut aurora = MiniPlayerThemeProfile::built_in(DEFAULT_MINI_PLAYER_STYLE_ID);
        aurora.background.kind = MiniPlayerBackgroundKind::Solid;
        aurora.background.solid_color = "#101218".into();
        aurora.background.fallback_color = "#101218".into();
        aurora.appearance.accent_mode = MiniPlayerAccentMode::Track;

        // Near-black cover dominant color gets stepped up to >= 3.0 WCAG contrast ratio.
        let resolved = resolve_mini_player_palette(
            &aurora,
            "#151822",
            Some("#101218"),
            ExperienceWindowTheme::Default,
        );
        let ratio = theme_contrast_ratio(&resolved.accent_hex, "#101218", "#101218")
            .expect("valid contrast ratio");
        assert!(ratio >= 3.0);

        // Porcelain light style keeps dark ink and accessible accent.
        let porcelain = MiniPlayerThemeProfile::built_in(PORCELAIN_MINI_PLAYER_STYLE_ID);
        let light_pal = resolve_mini_player_palette(
            &porcelain,
            "#e8eaf6",
            Some("#f4f5fb"),
            ExperienceWindowTheme::Default,
        );
        assert_eq!(light_pal.glass_tone, MaterialTone::Light);

        // Mouse wheel ±5% volume HUD & 1100ms timeout + tau=160ms smoothing.
        let work = LogicalRect::new(0, 0, 1920, 1080);
        let mut win = MiniPlayerWindow::new(
            MiniPlayerSettings::default(),
            work,
            MiniPlayerCallbacks::default(),
        );
        let t0 = Instant::now();
        win.handle_volume_wheel(1.0, t0);
        assert!(win.volume_hud_visible);
        assert!((win.state.volume - 0.75).abs() < 1e-6);
        win.step_animations(t0 + Duration::from_millis(1200), 1200);
        assert!(!win.volume_hud_visible);
    }

    #[test]
    fn loading_mini_cannot_toggle_play_until_transport_is_ready() {
        let commands = Arc::new(std::sync::Mutex::new(Vec::new()));
        let received = commands.clone();
        let mut win = MiniPlayerWindow::new(MiniPlayerSettings::default(), LogicalRect::new(0, 0, 1920, 1080), MiniPlayerCallbacks {
            on_command: Some(Arc::new(move |command| received.lock().unwrap().push(command))), ..Default::default()
        });
        win.state.track = Some(crate::common::MiniPlayerTrackSnapshot::default());
        win.state.is_loading = true;
        win.toggle_play();
        win.handle_shortcut_key("space", &gpui::Modifiers::default(), false, Instant::now(), 0);
        assert!(commands.lock().unwrap().is_empty());
        win.state.is_loading = false;
        win.toggle_play();
        assert_eq!(*commands.lock().unwrap(), [MiniPlayerCommand::TogglePlay]);
    }

    #[test]
    fn mini_artwork_respects_full_reduced_off_and_system_motion() {
        use twilight_core::MotionPreference as Motion;
        let mut win = MiniPlayerWindow::new(
            MiniPlayerSettings::default(), LogicalRect::new(0, 0, 1920, 1080), MiniPlayerCallbacks::default(),
        );
        for (preference, os_reduced, paused_scale) in [
            (Motion::Full, false, 0.93), (Motion::Full, true, 0.93),
            (Motion::Reduced, false, 1.0), (Motion::Off, false, 1.0),
            (Motion::System, false, 0.93), (Motion::System, true, 1.0),
        ] {
            win.set_motion_preference(preference, os_reduced);
            win.state.is_playing = false;
            assert_eq!(win.artwork_scale(), paused_scale, "{preference:?}, OS reduced={os_reduced}");
            win.state.is_playing = true;
            assert_eq!(win.artwork_scale(), 1.0);
            if paused_scale == 1.0 {
                assert_eq!(win.equalizer_heights(0), [0.45, 0.80, 0.60]);
                assert_eq!(win.equalizer_heights(370), [0.45, 0.80, 0.60]);
            } else {
                assert_ne!(win.equalizer_heights(0), win.equalizer_heights(370));
            }
        }
    }

    #[test]
    fn mini_player_radio_timing_show_remaining_persistence_and_shortcuts() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use crate::common::MiniPlayerTrackSnapshot;
        let cmds = Arc::new(Mutex::new(Vec::<MiniPlayerCommand>::new()));
        let cmds_cb = cmds.clone();
        let persisted = Arc::new(AtomicUsize::new(0));
        let persisted_cb = persisted.clone();
        let returned = Arc::new(AtomicUsize::new(0));
        let returned_cb = returned.clone();

        let callbacks = MiniPlayerCallbacks {
            on_command: Some(Arc::new(move |c| cmds_cb.lock().unwrap().push(c))),
            persist: Some(Arc::new(move |_, next| {
                persisted_cb.fetch_add(1, Ordering::Relaxed);
                MiniPlayerReceipt {
                    current: next.clone(),
                    error: None,
                }
            })),
            on_return_to_main: Some(Arc::new(move || {
                returned_cb.fetch_add(1, Ordering::Relaxed);
            })),
            ..Default::default()
        };

        let work = LogicalRect::new(0, 0, 1920, 1080);
        let mut win = MiniPlayerWindow::new(MiniPlayerSettings::default(), work, callbacks);
        let t0 = Instant::now();

        // Independent MiniPlayer uses the source duration/position even when the main bar
        // classifies this track as live. Its original snapshot has no live policy field.
        win.set_state(
            MiniPlayerStateSnapshot {
                track: Some(MiniPlayerTrackSnapshot {
                    id: "radio:1".into(),
                    title: "Live FM".into(),
                    artist: "Station".into(),
                    ..Default::default()
                }),
                is_playing: true,
                is_live: true,
                duration: 24.0,
                current_time: 5.0,
                volume: 0.6,
                favorite_available: true,
                ..Default::default()
            },
            1_000,
        );
        assert!((win.raw_progress_percent(1_000) - 100.0 * 5.0 / 24.0).abs() < 0.0001);
        win.toggle_remaining_time();
        assert!(win.settings.show_remaining);
        assert_eq!(persisted.load(Ordering::Relaxed), 1);
        assert_eq!(
            win.handle_shortcut_key("right", &gpui::Modifiers::default(), false, t0, 1_000),
            MiniKeyAction::Handled
        );
        assert_eq!(*cmds.lock().unwrap(), [MiniPlayerCommand::Seek { value: 10.0 }]);
        assert_eq!(win.state.captured_at_ms, Some(1_000));
        assert_eq!(win.state_received_at_ms, 1_000);

        // Unknown-duration radio retains the source keyboard seek and reports 0% progress.
        win.state.duration = 0.0;
        win.seek_by(5.0, 1_000);
        assert_eq!(win.raw_progress_percent(1_000), 0.0);
        assert_eq!(win.state.current_time, 15.0);
        win.seek_by(-30.0, 1_000);
        assert_eq!(win.state.current_time, 0.0);
        assert_eq!(
            std::mem::take(&mut *cmds.lock().unwrap()),
            [MiniPlayerCommand::Seek { value: 10.0 }, MiniPlayerCommand::Seek { value: 15.0 }, MiniPlayerCommand::Seek { value: 0.0 }]
        );
        win.settings.show_remaining = false;
        persisted.store(0, Ordering::Relaxed);

        // 2. On-demand track enables show_remaining persistence & all keyboard shortcuts.
        win.set_state(
            MiniPlayerStateSnapshot {
                track: Some(MiniPlayerTrackSnapshot {
                    id: "local:1".into(),
                    title: "Song".into(),
                    artist: "Artist".into(),
                    ..Default::default()
                }),
                is_playing: true,
                is_live: false,
                duration: 30.0,
                current_time: 10.0,
                volume: 0.6,
                favorite_available: true,
                ..Default::default()
            },
            2_000,
        );
        win.toggle_remaining_time();
        assert!(win.settings.show_remaining);
        assert_eq!(persisted.load(Ordering::Relaxed), 1);

        let none = gpui::Modifiers::default();
        let ctrl = gpui::Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(
            win.handle_shortcut_key("space", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("right", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("left", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("right", &ctrl, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("left", &ctrl, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("up", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("down", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(
            win.handle_shortcut_key("m", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert_eq!(win.state.volume, 0.0);
        assert_eq!(
            win.handle_shortcut_key("m", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert!((win.state.volume - 0.6).abs() < 1e-6);
        assert_eq!(
            win.handle_shortcut_key("l", &none, false, t0, 2_000),
            MiniKeyAction::Handled
        );
        assert!(win.state.favorite_liked);

        let recorded = std::mem::take(&mut *cmds.lock().unwrap());
        assert_eq!(
            recorded,
            vec![
                MiniPlayerCommand::TogglePlay,
                MiniPlayerCommand::Seek { value: 15.0 },
                MiniPlayerCommand::Seek { value: 10.0 },
                MiniPlayerCommand::Next,
                MiniPlayerCommand::Previous,
                MiniPlayerCommand::SetVolume { value: 0.65 },
                MiniPlayerCommand::SetVolume { value: 0.6 },
                MiniPlayerCommand::SetVolume { value: 0.0 },
                MiniPlayerCommand::SetVolume { value: 0.6 },
                MiniPlayerCommand::ToggleFavorite,
            ]
        );

        // 3. While customizer is open, playback shortcuts are ignored and Escape closes customizer first.
        win.set_customizer_open(true);
        assert!(win.customizer_open);
        assert_eq!(
            win.handle_shortcut_key("space", &none, false, t0, 2_000),
            MiniKeyAction::Ignored
        );
        assert!(cmds.lock().unwrap().is_empty());
        assert!(matches!(
            win.handle_shortcut_key("escape", &none, false, t0, 2_000),
            MiniKeyAction::ClosedCustomizer(_)
        ));
        assert!(!win.customizer_open);
        assert_eq!(returned.load(Ordering::Relaxed), 0);

        // Second Escape returns to main window.
        assert_eq!(
            win.handle_shortcut_key("escape", &none, false, t0, 2_000),
            MiniKeyAction::ReturnToMain
        );
    }

    #[test]
    fn mini_player_settings_show_remaining_roundtrip() {
        let mut s = MiniPlayerSettings::default();
        assert!(!s.show_remaining);
        s.show_remaining = true;
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["showRemaining"], serde_json::json!(true));
        let parsed: MiniPlayerSettings = serde_json::from_value(json).unwrap();
        assert!(parsed.show_remaining);

        // Missing field defaults to false
        let mut without = serde_json::to_value(MiniPlayerSettings::default()).unwrap();
        without.as_object_mut().unwrap().remove("showRemaining");
        let parsed_default: MiniPlayerSettings = serde_json::from_value(without).unwrap();
        assert!(!parsed_default.show_remaining);
    }
}
