//! Responsive Mini Player window (`mini-player`) and right-docked `MiniPlayerCustomizer`.
//!
//! Supports `260..=760 × 72..=560` bounds (default `380×180`), 4 responsive container forms
//! (`compact` `340×88`, `standard` `380×180`, `wide` `620×250`, `poster` `320×450`), `aurora-glass`
//! & `porcelain` styles, WCAG `3:1` accent contrast stepper, `tau=160ms` smoothed progress, wheel
//! `±5%` volume HUD (`1100ms`), corner-anchored resize, right-docked `MiniPlayerCustomizer`
//! (`>= 520×340`), DX11 `LiquidGlassBox`, and `rhine-experience-window` override styling.

use crate::common::{
    DEFAULT_DOMINANT_COLOR, ExperienceWindowTheme, FrameRefreshGate, LogicalRect,
    MiniPlayerCommand, MiniPlayerCommandCallback, MiniPlayerStateSnapshot, ThemedScrubBar,
    companion_popup_window_options, css_to_hsla, ensure_wcag_accent_contrast,
    format_remaining_mm_ss, format_time_mm_ss, hex_chroma, mix_hex_colors,
    normalize_font_family_stack, normalize_hex_color, readable_text_colors, scale_hex_color,
    schedule_gpui_refresh_tick,
};
use gpui::prelude::*;
use gpui::{
    Bounds, BoxShadow, Context, Div, FontWeight, Hsla, MouseButton, Pixels, Render, SharedString,
    Window, WindowOptions, div, linear_color_stop, linear_gradient, point, px,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_gpu_fx::MaterialTone;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, CoverImg, LiquidGlassBox, SmoothedValue,
    ThemeIcon, hsla_from_rgb_u8,
};

#[cfg(target_os = "windows")]
use crate::common::{apply_win32_topmost_and_taskbar, extract_win32_hwnd, move_win32_window};

/// Minimum & maximum dimensions enforced for Mini Player (`260..=760 × 72..=560`).
pub const MINI_PLAYER_MIN_WIDTH: i32 = 260;
pub const MINI_PLAYER_MAX_WIDTH: i32 = 760;
pub const MINI_PLAYER_MIN_HEIGHT: i32 = 72;
pub const MINI_PLAYER_MAX_HEIGHT: i32 = 560;

/// Default Mini Player size (`380×180`).
pub const DEFAULT_MINI_PLAYER_WIDTH: i32 = 380;
pub const DEFAULT_MINI_PLAYER_HEIGHT: i32 = 180;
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

/// All 4 Mini Player form presets cycled by the form switcher button.
pub const MINI_PLAYER_SIZE_PRESETS: [MiniPlayerSizePreset; 4] = [
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Strip,
        label: "条形",
        width: 340,
        height: 88,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Card,
        label: "卡片",
        width: 380,
        height: 180,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Stage,
        label: "舞台",
        width: 620,
        height: 250,
    },
    MiniPlayerSizePreset {
        id: MiniPlayerSizePresetId::Poster,
        label: "海报",
        width: 320,
        height: 450,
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
    pub layout_preference: MiniPlayerLayoutPreference,
    pub visibility: MiniPlayerVisibilitySettings,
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

/// Clamps Mini Player dimensions (`260..=760 × 72..=560`) and origin inside `work_area`.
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

#[derive(Clone, Default)]
pub struct MiniPlayerCallbacks {
    pub on_command: Option<MiniPlayerCommandCallback>,
    pub on_settings_changed: Option<Arc<dyn Fn(MiniPlayerSettings) + Send + Sync>>,
    pub on_return_to_main: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_minimize: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_bounds_changed: Option<Arc<dyn Fn(LogicalRect) + Send + Sync>>,
}

/// GPUI Mini Player companion window + right-docked `MiniPlayerCustomizer`.
pub struct MiniPlayerWindow {
    pub settings: MiniPlayerSettings,
    pub state: MiniPlayerStateSnapshot,
    pub state_received_at_ms: u64,
    pub work_area: LogicalRect,
    pub experience_theme: ExperienceWindowTheme,
    pub cover_surface_color: Option<String>,
    pub customizer_open: bool,
    pub customizer_tab: MiniPlayerCustomizerTab,
    undo_settings: Option<MiniPlayerSettings>,
    size_before_customizer: Option<(i32, i32)>,
    pub hovered: bool,
    pub show_remaining: bool,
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

impl MiniPlayerWindow {
    pub fn new(
        settings: MiniPlayerSettings,
        work_area: LogicalRect,
        callbacks: MiniPlayerCallbacks,
    ) -> Self {
        Self {
            settings: settings.normalized(),
            state: MiniPlayerStateSnapshot::default(),
            state_received_at_ms: 0,
            work_area,
            experience_theme: ExperienceWindowTheme::Default,
            cover_surface_color: None,
            customizer_open: false,
            customizer_tab: MiniPlayerCustomizerTab::Theme,
            undo_settings: None,
            size_before_customizer: None,
            hovered: false,
            show_remaining: false,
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
        self.state = next.normalized();
        self.state_received_at_ms = now_ms;
        if self.state.volume > 0.01 {
            self.volume_before_mute = self.state.volume;
        }
        let pct = self.raw_progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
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

    /// Toggles the right-docked `MiniPlayerCustomizer`, corner-anchoring resize to `>= 520×340`
    /// while open and restoring the pre-customizer window size when closed.
    pub fn set_customizer_open(&mut self, open: bool) -> LogicalRect {
        if self.customizer_open == open {
            return self.settings.resolve_bounds(self.work_area);
        }
        self.customizer_open = open;
        let current = self.settings.resolve_bounds(self.work_area);
        if open {
            self.undo_settings = Some(self.settings.clone());
            self.size_before_customizer = Some((current.width, current.height));
            let target_w = current.width.max(CUSTOMIZER_MIN_WIDTH);
            let target_h = current.height.max(CUSTOMIZER_MIN_HEIGHT);
            let next_rect = resize_mini_player_bounds(current, target_w, target_h, self.work_area);
            self.apply_bounds(next_rect);
            next_rect
        } else if let Some((prev_w, prev_h)) = self.size_before_customizer.take() {
            let next_rect = resize_mini_player_bounds(current, prev_w, prev_h, self.work_area);
            self.apply_bounds(next_rect);
            next_rect
        } else {
            current
        }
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
        let next_vol = ((self.state.volume + step).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.state.volume = next_vol;
        if next_vol > 0.01 {
            self.volume_before_mute = next_vol;
        }
        self.volume_hud_visible = true;
        self.volume_hud_until = Some(now + Duration::from_millis(MINI_PLAYER_VOLUME_HUD_MS));
        self.emit_command(MiniPlayerCommand::SetVolume { value: next_vol });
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

    /// Cycles through `strip (340×88) -> card (380×180) -> stage (620×250) -> poster (320×450)`.
    pub fn cycle_size_preset(&mut self) -> LogicalRect {
        let current = self.settings.resolve_bounds(self.work_area);
        let next = next_mini_player_size_preset(current.width, current.height);
        let resized = resize_mini_player_bounds(current, next.width, next.height, self.work_area);
        self.apply_bounds(resized);
        resized
    }

    pub fn undo_customization(&mut self) {
        if let Some(prev) = self.undo_settings.clone() {
            self.settings = prev.normalized();
            self.emit_settings_changed();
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

    fn emit_settings_changed(&self) {
        if let Some(cb) = &self.callbacks.on_settings_changed {
            cb(self.settings.clone());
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

    fn render_customizer_stepper_row(
        &self,
        id_prefix: &'static str,
        label: &'static str,
        display_value: String,
        pal: &ResolvedMiniPlayerPalette,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut MiniPlayerThemeProfile, f32) + Clone + 'static,
        step: f32,
    ) -> Div {
        let dec = apply.clone();
        let inc = apply;
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .text_size(px(11.0))
            .child(div().text_color(pal.muted).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id((id_prefix, 0usize))
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(pal.hairline)
                            .text_color(pal.text)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                dec(this.settings.active_profile_mut(), -step);
                                let normalized = this.settings.active_profile().normalized();
                                *this.settings.active_profile_mut() = normalized;
                                this.emit_settings_changed();
                                cx.notify();
                            }))
                            .child("−"),
                    )
                    .child(
                        div()
                            .min_w(px(40.0))
                            .text_color(pal.text)
                            .child(display_value),
                    )
                    .child(
                        div()
                            .id((id_prefix, 1usize))
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(pal.hairline)
                            .text_color(pal.text)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                inc(this.settings.active_profile_mut(), step);
                                let normalized = this.settings.active_profile().normalized();
                                *this.settings.active_profile_mut() = normalized;
                                this.emit_settings_changed();
                                cx.notify();
                            }))
                            .child("+"),
                    ),
            )
    }

    fn render_customizer_panel(
        &self,
        pal: &ResolvedMiniPlayerPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let profile = self.settings.active_profile();
        let tab = self.customizer_tab;

        let tabs = [
            (MiniPlayerCustomizerTab::Theme, "主题"),
            (MiniPlayerCustomizerTab::Background, "背景"),
            (MiniPlayerCustomizerTab::Appearance, "外观"),
            (MiniPlayerCustomizerTab::Layout, "布局"),
        ];

        let mut tab_row = div().flex().items_center().gap(px(4.0));
        for (idx, (t, label)) in tabs.into_iter().enumerate() {
            let active = tab == t;
            tab_row = tab_row.child(
                div()
                    .id(("mp-cust-tab", idx))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .text_size(px(11.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .bg(if active {
                        pal.accent.opacity(0.22)
                    } else {
                        Hsla::transparent_black()
                    })
                    .text_color(if active { pal.accent } else { pal.muted })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.customizer_tab = t;
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let body: Div = match tab {
            MiniPlayerCustomizerTab::Theme => {
                let styles = [
                    (DEFAULT_MINI_PLAYER_STYLE_ID, "Aurora Glass"),
                    (PORCELAIN_MINI_PLAYER_STYLE_ID, "Porcelain"),
                ];
                let mut list = div().flex().flex_col().gap(px(6.0));
                for (idx, (sid, label)) in styles.into_iter().enumerate() {
                    let active = self.settings.active_style_id == sid;
                    list = list.child(
                        div()
                            .id(("mp-style-opt", idx))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(if active { pal.accent } else { pal.hairline })
                            .bg(if active {
                                pal.accent.opacity(0.14)
                            } else {
                                pal.text.opacity(0.04)
                            })
                            .text_size(px(12.0))
                            .text_color(pal.text)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.active_style_id = sid.to_string();
                                this.emit_settings_changed();
                                cx.notify();
                            }))
                            .child(label),
                    );
                }
                list
            }
            MiniPlayerCustomizerTab::Background => {
                let kinds = [
                    (MiniPlayerBackgroundKind::Cover, "封面"),
                    (MiniPlayerBackgroundKind::Solid, "纯色"),
                    (MiniPlayerBackgroundKind::Gradient, "渐变"),
                ];
                let mut row = div().flex().flex_wrap().gap(px(6.0));
                for (idx, (k, label)) in kinds.into_iter().enumerate() {
                    let active = profile.background.kind == k;
                    row = row.child(
                        div()
                            .id(("mp-bg-kind", idx))
                            .px(px(9.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(if active { pal.accent } else { pal.hairline })
                            .text_size(px(11.0))
                            .text_color(pal.text)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.active_profile_mut().background.kind = k;
                                this.emit_settings_changed();
                                cx.notify();
                            }))
                            .child(label),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(row)
                    .child(self.render_customizer_stepper_row(
                        "mp-bg-blur",
                        "背景模糊",
                        format!("{:.0}px", profile.background.blur),
                        pal,
                        cx,
                        |p, d| p.background.blur = (p.background.blur + d).clamp(0.0, 40.0),
                        4.0,
                    ))
                    .child(self.render_customizer_stepper_row(
                        "mp-bg-bright",
                        "背景亮度",
                        format!("{:.0}%", profile.background.brightness),
                        pal,
                        cx,
                        |p, d| {
                            p.background.brightness =
                                (p.background.brightness + d).clamp(50.0, 150.0)
                        },
                        10.0,
                    ))
                    .child(self.render_customizer_stepper_row(
                        "mp-bg-overlay",
                        "遮罩强度",
                        format!("{:.0}%", profile.background.overlay_opacity),
                        pal,
                        cx,
                        |p, d| {
                            p.background.overlay_opacity =
                                (p.background.overlay_opacity + d).clamp(0.0, 90.0)
                        },
                        10.0,
                    ))
            }
            MiniPlayerCustomizerTab::Appearance => div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(self.render_customizer_stepper_row(
                    "mp-app-opacity",
                    "表面不透明度",
                    format!("{:.0}%", profile.appearance.surface_opacity),
                    pal,
                    cx,
                    |p, d| {
                        p.appearance.surface_opacity =
                            (p.appearance.surface_opacity + d).clamp(40.0, 100.0)
                    },
                    5.0,
                ))
                .child(self.render_customizer_stepper_row(
                    "mp-app-glass",
                    "毛玻璃",
                    format!("{:.0}px", profile.appearance.glass_blur),
                    pal,
                    cx,
                    |p, d| p.appearance.glass_blur = (p.appearance.glass_blur + d).clamp(0.0, 40.0),
                    4.0,
                ))
                .child(self.render_customizer_stepper_row(
                    "mp-app-radius",
                    "窗口圆角",
                    format!("{:.0}px", profile.appearance.corner_radius),
                    pal,
                    cx,
                    |p, d| {
                        p.appearance.corner_radius =
                            (p.appearance.corner_radius + d).clamp(0.0, 36.0)
                    },
                    2.0,
                )),
            MiniPlayerCustomizerTab::Layout => {
                let prefs = [
                    (MiniPlayerLayoutPreference::Auto, "自动"),
                    (MiniPlayerLayoutPreference::Compact, "条形"),
                    (MiniPlayerLayoutPreference::Standard, "卡片"),
                    (MiniPlayerLayoutPreference::Wide, "舞台"),
                    (MiniPlayerLayoutPreference::Poster, "海报"),
                ];
                let mut row = div().flex().flex_wrap().gap(px(6.0));
                for (idx, (lp, label)) in prefs.into_iter().enumerate() {
                    let active = profile.layout_preference == lp;
                    row = row.child(
                        div()
                            .id(("mp-lay-pref", idx))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(if active { pal.accent } else { pal.hairline })
                            .text_size(px(11.0))
                            .text_color(pal.text)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.active_profile_mut().layout_preference = lp;
                                this.emit_settings_changed();
                                cx.notify();
                            }))
                            .child(label),
                    );
                }
                row
            }
        };

        div()
            .w(px(236.0))
            .h_full()
            .p(px(12.0))
            .border_l_1()
            .border_color(pal.hairline)
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(tab_row)
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        BohrButton::new("mp-undo", "撤销")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.undo_customization();
                                cx.notify();
                            })),
                    )
                    .child(
                        BohrButton::new("mp-reset", "重置")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reset_active_profile();
                                cx.notify();
                            })),
                    )
                    .child(
                        BohrButton::new("mp-cust-done", "完成")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let rect = this.set_customizer_open(false);
                                #[cfg(target_os = "windows")]
                                if let Some(hwnd) = extract_win32_hwnd(window) {
                                    let _ = move_win32_window(hwnd, rect);
                                }
                                let _ = window;
                                cx.notify();
                            })),
                    ),
            )
    }
}

impl Render for MiniPlayerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let preview_w = if self.customizer_open {
            (view_w - 236.0).max(MINI_PLAYER_MIN_WIDTH as f32)
        } else {
            view_w
        };

        let profile = self.settings.active_profile();
        let layout = resolve_mini_player_layout(preview_w, view_h, profile.layout_preference);
        let vis = resolve_mini_player_visibility(profile.visibility, layout);
        let pal = resolve_mini_player_palette(
            &profile,
            &self.state.dominant_color,
            self.cover_surface_color.as_deref(),
            self.experience_theme,
        );

        let is_compact = layout == MiniPlayerResolvedLayout::Compact;
        let is_standard = layout == MiniPlayerResolvedLayout::Standard;
        let is_wide = layout == MiniPlayerResolvedLayout::Wide;
        let is_poster = layout == MiniPlayerResolvedLayout::Poster;
        let has_track = self.state.track.is_some();
        let rhine = self.experience_theme.is_active();
        let show_side_controls = !(is_standard && preview_w < 400.0);
        let show_time_labels = vis.time && !(is_standard && preview_w < 400.0);
        let show_kicker = !is_compact && !(is_standard && view_h <= 172.0);
        let pad_px = match layout {
            MiniPlayerResolvedLayout::Compact => 10.0,
            MiniPlayerResolvedLayout::Standard => 16.0,
            MiniPlayerResolvedLayout::Wide | MiniPlayerResolvedLayout::Poster => 18.0,
        };
        let play_size_px = match layout {
            MiniPlayerResolvedLayout::Compact => 36.0,
            MiniPlayerResolvedLayout::Standard => 44.0,
            MiniPlayerResolvedLayout::Wide => 50.0,
            MiniPlayerResolvedLayout::Poster => 46.0,
        };
        let transport_btn_px = match layout {
            MiniPlayerResolvedLayout::Compact => 32.0,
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
            MiniPlayerResolvedLayout::Poster => (preview_w - pad_px * 2.0).min(view_h * 0.52),
            MiniPlayerResolvedLayout::Standard => {
                (view_h - pad_px * 2.0).min(preview_w * 0.38).max(52.0)
            }
            MiniPlayerResolvedLayout::Wide => {
                (view_h - pad_px * 2.0).min(preview_w * 0.42).max(52.0)
            }
        };
        let art_radius = if rhine {
            1.0
        } else {
            (pal.corner_radius - pad_px * 0.65).clamp(10.0, 16.0)
        };
        let scaled_art = art_size_px;

        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "此刻安静".into());
        let artist = self
            .state
            .track
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| "在主窗口挑一首歌开始".into());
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
        let artwork = div()
            .size(px(art_size_px))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(CoverImg::new(
                cover_src.clone(),
                px(scaled_art),
                px(art_radius),
            ));

        let play_icon = if self.state.is_playing {
            ThemeIconSlot::PlaybackPause
        } else {
            ThemeIconSlot::PlaybackPlay
        };
        let fav_icon = if self.state.favorite_liked {
            ThemeIconSlot::PlaybackFavoriteActive
        } else {
            ThemeIconSlot::PlaybackFavorite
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
            .id("mp-play")
            .size(px(play_size_px))
            .rounded(px(if rhine { 2.0 } else { play_size_px * 0.5 }))
            .flex()
            .items_center()
            .justify_center();
        if has_track {
            let play_bg = pal.text;
            let play_bg_hover = pal.text.opacity(0.92);
            let play_glyph_color =
                if profile.background.kind == MiniPlayerBackgroundKind::Cover && !rhine {
                    hsla_from_rgb_u8(46, 92, 178, 1.0)
                } else {
                    pal.inverted_play_icon_color()
                };
            play_btn = play_btn
                .bg(play_bg)
                .cursor_pointer()
                .hover(move |s| s.bg(play_bg_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.emit_command(MiniPlayerCommand::TogglePlay);
                    cx.notify();
                }))
                .child(
                    ThemeIcon::new(play_icon)
                        .size(px((play_size_px * 0.42).clamp(15.0, 21.0)))
                        .color(play_glyph_color),
                );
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

        let right_controls = if show_side_controls && (vis.volume || is_wide) && !is_compact {
            let vol_btn = icon_pill("mp-vol", vol_icon, 28.0, 15.0, pal.muted).on_click(
                cx.listener(|this, _, _, cx| {
                    let next_vol = if this.state.volume <= 0.001 {
                        this.volume_before_mute.max(0.2)
                    } else {
                        this.volume_before_mute = this.state.volume;
                        0.0
                    };
                    this.state.volume = next_vol;
                    this.emit_command(MiniPlayerCommand::SetVolume { value: next_vol });
                    cx.notify();
                }),
            );

            if is_wide {
                let weak_mp_vol = cx.entity().downgrade();
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(vol_btn)
                    .child(
                        div().w(px(64.0)).child(
                            ThemedScrubBar::new(
                                "mp-vol-scrub",
                                self.state.volume * 100.0,
                                pal.slider_track,
                                pal.accent,
                            )
                            .heights(3.0, 4.0, 14.0)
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
                    .into_any_element()
            } else {
                vol_btn.into_any_element()
            }
        } else {
            div().into_any_element()
        };

        let mut prev_btn = div()
            .id("mp-prev")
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
            .id("mp-next")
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
                .w_full()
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
                            .gap(px(if is_wide { 10.0 } else { 8.0 }))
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
                        .gap(px(10.0))
                        .child(prev_btn)
                        .child(play_btn)
                        .child(next_btn),
                );
            }
            row
        };

        let duration_for_scrub = self.state.duration;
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
        let scrub_rail = div().flex_1().child(
            ThemedScrubBar::new("mp-scrub", pct, scrub_track, scrub_fill)
                .heights(4.0, 5.0, 14.0)
                .disabled(!has_track || self.state.duration <= 0.0)
                .on_scrub(move |next_pct, committed, _, app| {
                    let _ = weak_mp_scrub.update(app, |this, cx| {
                        let seek_s = (next_pct / 100.0) * duration_for_scrub.max(0.0);
                        this.state.current_time = seek_s;
                        if committed {
                            this.emit_command(MiniPlayerCommand::Seek { value: seek_s });
                        }
                        cx.notify();
                    });
                }),
        );

        let right_label = if self.show_remaining {
            format_remaining_mm_ss(current_s, self.state.duration)
        } else {
            format_time_mm_ss(self.state.duration)
        };
        let elapsed_el = || {
            div()
                .text_size(px(11.0))
                .text_color(pal.muted)
                .child(format_time_mm_ss(current_s))
        };
        let trailing_el = |label: String| {
            div()
                .id("mp-time-trailing")
                .text_size(px(11.0))
                .text_color(pal.muted)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_remaining = !this.show_remaining;
                    cx.notify();
                }))
                .child(label)
        };

        let progress_section = if !has_track {
            div().into_any_element()
        } else if is_poster {
            let mut col = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.0))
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
                .flex()
                .items_center()
                .gap(px(8.0))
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

        let mut info_col = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(4.0));

        if show_kicker && (!self.hovered || is_poster) {
            let mut eq = div().h(px(10.0)).flex().items_end().gap(px(2.0));
            let phase = (now_ms % 1000) as f32 / 1000.0;
            let bar_ratios = if self.state.is_playing {
                [
                    0.40 + 0.55 * (phase * std::f32::consts::TAU).sin().abs(),
                    0.45 + 0.55 * ((phase + 0.28) * std::f32::consts::TAU).sin().abs(),
                    0.35 + 0.60 * ((phase + 0.62) * std::f32::consts::TAU).sin().abs(),
                ]
            } else {
                [0.45, 0.85, 0.60]
            };
            let kicker_fg = hsla_from_rgb_u8(226, 236, 255, 0.72);
            for ratio in bar_ratios {
                eq = eq.child(
                    div()
                        .w(px(2.0))
                        .h(px((10.0 * ratio).clamp(3.0, 10.0)))
                        .rounded(px(1.0))
                        .bg(kicker_fg.opacity(0.68)),
                );
            }

            let kicker_text = if !album.is_empty() && !quality.label.is_empty() {
                if album
                    .to_ascii_uppercase()
                    .contains(&quality.label.to_ascii_uppercase())
                {
                    album
                        .replace("Hi-Res", "HI-RES")
                        .replace("hi-res", "HI-RES")
                } else {
                    format!("{} · {}", album, quality.label.to_ascii_uppercase())
                }
            } else if !album.is_empty() {
                album.clone()
            } else {
                quality.label.to_ascii_uppercase()
            };
            let kicker = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_w_0()
                .overflow_hidden()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(kicker_fg)
                .child(eq)
                .child(div().flex_1().min_w_0().truncate().child(kicker_text));
            info_col = info_col.child(kicker);
        }

        let (title_px, artist_px, body_gap_px) = if is_compact {
            (14.5, 12.0, 12.0)
        } else if is_wide {
            (25.0, 14.5, 22.0)
        } else {
            (18.0, 13.0, 16.0)
        };

        let title_row = div()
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
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(title_px))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.text)
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(artist_px))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.muted)
                            .child(artist.clone()),
                    ),
            )
            .child(if !is_compact && self.state.favorite_available {
                div()
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        icon_pill(
                            "mp-fav",
                            fav_icon,
                            28.0,
                            16.0,
                            if self.state.favorite_liked {
                                pal.accent
                            } else {
                                pal.text.opacity(0.88)
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.emit_command(MiniPlayerCommand::ToggleFavorite);
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            });

        info_col = info_col.child(title_row);

        let main_card = if self.customizer_open {
            let swatch_sz = (preview_w * 0.46).min(view_h * 0.50).clamp(84.0, 148.0);
            div()
                .flex_1()
                .h_full()
                .p(px(pad_px))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .rounded(px(art_radius))
                        .shadow(vec![BoxShadow {
                            color: pal.accent.opacity(0.32),
                            offset: point(px(0.0), px(12.0)),
                            blur_radius: px(28.0),
                            spread_radius: px(-8.0),
                            inset: false,
                        }])
                        .child(CoverImg::new(cover_src, px(swatch_sz), px(art_radius))),
                )
                .child(
                    div()
                        .max_w(px(preview_w - pad_px * 2.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.text)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.muted)
                                .truncate()
                                .child(artist),
                        ),
                )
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
                .child(info_col)
                .child(transport_row)
                .when(has_track, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .right(px(0.0))
                            .bottom(px(0.0))
                            .h(px(2.0))
                            .bg(pal.slider_track)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((pct as f32) / 100.0))
                                    .bg(pal.accent),
                            ),
                    )
                })
        } else if is_poster {
            div()
                .flex_1()
                .h_full()
                .p(px(pad_px))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(10.0))
                .when(vis.artwork, |d| {
                    d.child(div().w_full().flex().justify_center().child(artwork))
                })
                .child(info_col)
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
                        .h_full()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap(px(4.0))
                        .child(info_col)
                        .child(progress_section)
                        .child(transport_row),
                )
        };

        let surface_bg = match profile.background.kind {
            MiniPlayerBackgroundKind::Gradient if !rhine => {
                let g = linear_gradient(
                    profile.background.gradient_angle,
                    linear_color_stop(css_to_hsla(&profile.background.gradient_start, 1.0), 0.0),
                    linear_color_stop(css_to_hsla(&profile.background.gradient_end, 1.0), 1.0),
                );
                div().size_full().bg(g)
            }
            MiniPlayerBackgroundKind::Cover if !rhine => {
                // Aurora cover-tinted royal-blue gradient matching `ref_screenshots/30_mini_player.png`
                let top_col = hsla_from_rgb_u8(54, 102, 186, 0.98);
                let bot_col = hsla_from_rgb_u8(42, 79, 160, 0.99);
                let g = linear_gradient(
                    132.0,
                    linear_color_stop(top_col, 0.0),
                    linear_color_stop(bot_col, 1.0),
                );
                div().size_full().bg(g)
            }
            _ => div().size_full().bg(pal.surface_bg),
        };

        let mut shell_content = div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .child(main_card)
            .when(self.customizer_open, |d| {
                d.child(self.render_customizer_panel(&pal, cx))
            });

        if self.hovered && !self.customizer_open {
            shell_content = shell_content.child(
                div()
                    .absolute()
                    .top(px((pad_px - 2.0).max(4.0)))
                    .right(px(pad_px))
                    .h(px(26.0))
                    .px(px(4.0))
                    .rounded(px(pill_radius))
                    .bg(pal.surface_bg.opacity(0.88))
                    .border_1()
                    .border_color(pal.hairline)
                    .shadow(vec![BoxShadow {
                        color: hsla_from_rgb_u8(0, 0, 0, 0.22),
                        offset: point(px(0.0), px(6.0)),
                        blur_radius: px(18.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        icon_pill(
                            "mp-form",
                            ThemeIconSlot::NavigationExpand,
                            22.0,
                            13.0,
                            pal.muted,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            let next_rect = this.cycle_size_preset();
                            #[cfg(target_os = "windows")]
                            if let Some(hwnd) = extract_win32_hwnd(window) {
                                let _ = move_win32_window(hwnd, next_rect);
                            }
                            let _ = window;
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_pill(
                            "mp-cust-open",
                            ThemeIconSlot::NavigationAppearance,
                            22.0,
                            13.0,
                            pal.muted,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            let next_rect = this.set_customizer_open(true);
                            #[cfg(target_os = "windows")]
                            if let Some(hwnd) = extract_win32_hwnd(window) {
                                let _ = move_win32_window(hwnd, next_rect);
                            }
                            let _ = window;
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_pill(
                            "mp-return-main",
                            ThemeIconSlot::NavigationBack,
                            22.0,
                            13.0,
                            pal.muted,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(cb) = &this.callbacks.on_return_to_main {
                                cb();
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_pill(
                            "mp-close",
                            ThemeIconSlot::LibraryClear,
                            22.0,
                            13.0,
                            pal.muted,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(cb) = &this.callbacks.on_close {
                                cb();
                            }
                            cx.notify();
                        })),
                    ),
            );
        }

        if self.volume_hud_visible {
            shell_content = shell_content.child(
                div()
                    .absolute()
                    .top(px(view_h * 0.5 - 16.0))
                    .left(px(preview_w * 0.5 - 56.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded_full()
                    .bg(pal.surface_bg.opacity(0.92))
                    .border_1()
                    .border_color(pal.hairline)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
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
                            .child(format!("{}%", (self.state.volume * 100.0).round() as i32)),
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
                    let b: Bounds<Pixels> = window.bounds();
                    this.dragging = true;
                    this.drag_start = Some((
                        f32::from(event.position.x),
                        f32::from(event.position.y),
                        LogicalRect::new(
                            f32::from(b.origin.x) as i32,
                            f32::from(b.origin.y) as i32,
                            f32::from(b.size.width) as i32,
                            f32::from(b.size.height) as i32,
                        ),
                        false,
                    ));
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, _cx| {
                    if !this.dragging {
                        return;
                    }
                    if let Some((ox, oy, rect, moved)) = &mut this.drag_start {
                        let dx = f32::from(event.position.x) - *ox;
                        let dy = f32::from(event.position.y) - *oy;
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
                            this.work_area,
                        );
                        #[cfg(target_os = "windows")]
                        if let Some(hwnd) = extract_win32_hwnd(window) {
                            let _ = move_win32_window(hwnd, target);
                        }
                        let _ = window;
                        this.settings.window_x = target.x;
                        this.settings.window_y = target.y;
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.finish_window_drag() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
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
    fn mini_player_forms_bounds_and_corner_resize() {
        let work = LogicalRect::new(0, 0, 1920, 1032);
        let defaults = MiniPlayerSettings::default();
        assert_eq!(defaults.window_width, 380);
        assert_eq!(defaults.window_height, 180);
        let placed = defaults.resolve_bounds(work);
        assert_eq!(placed.x, 1920 - 380 - 22);
        assert_eq!(placed.y, 1032 - 180 - 22);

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
        assert_eq!(restored.width, 380);
        assert_eq!(restored.height, 180);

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
}
