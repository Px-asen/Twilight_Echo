//! Always-expanded Dynamic Island overlay window (`dynamic-island`) with Win32 `SetWindowRgn`
//! carving, 520ms square-AA transition guard, `cubic-bezier(0.22, 1, 0.36, 1)` pill morph,
//! cover-paletted capsule spectrum bars, 420ms auto-collapse, and Host / `ui:overlay` plugin ownership.

use crate::common::{
    LogicalRect, MiniPlayerCommand, MiniPlayerCommandCallback, MiniPlayerStateSnapshot,
    ThemedScrubBar, companion_popup_window_options, css_to_hsla, format_time_mm_ss,
    is_six_digit_hex, normalize_hex_color,
};
use gpui::prelude::*;
use gpui::{
    BoxShadow, Context, FontFallbacks, FontWeight, Hsla, MouseButton, Window,
    WindowOptions, div, linear_color_stop, linear_gradient, point, px, svg,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_ui::{CoverImg, CubicBezier, SmoothedValue, hsla_from_rgb_u8};
use twilight_win32::window_ops::DynamicIslandShapeTransition;

#[path = "island_motion.rs"]
mod motion;
#[path = "island_wave_view.rs"]
mod wave_view;
#[path = "island_text.rs"]
mod tracked_text;
use wave_view::IslandWaveView;

const SVG_ISLAND_STAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="m12 2.8 2.75 5.57 6.15.9-4.45 4.34 1.05 6.13L12 16.84l-5.5 2.9 1.05-6.13L3.1 9.27l6.15-.9L12 2.8Z"/></svg>"#;
const SVG_ISLAND_VOLUME_ON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 9v6h4l5 4V5L8 9H4z" fill="currentColor"/><path d="M16 8.5a5 5 0 0 1 0 7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>"#;
const SVG_ISLAND_VOLUME_MUTED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 9v6h4l5 4V5L8 9H4z" fill="currentColor"/><path d="m17 9 4 4m0-4-4 4" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>"#;

const SVG_ISLAND_RESTART: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M20 6v12l-8-6 8-6Zm-9.5 0v12l-8-6 8-6Z"/></svg>"#;
const SVG_ISLAND_PLAY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="m8 5 11 7-11 7z"/></svg>"#;
const SVG_ISLAND_PAUSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M4 3h6v18H4zm10 0h6v18h-6z"/></svg>"#;
const SVG_ISLAND_FORWARD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M4 6v12l8-6-8-6Zm9.5 0v12l8-6-8-6Z"/></svg>"#;

/// Formats remaining time for Dynamic Island matching `DynamicIslandApp.vue:478` (`−{{ formatTime(remaining) }}`).
/// Always prefixes Unicode MINUS (`U+2212`), including `−0:00` when `duration_seconds <= 0`.
pub fn format_island_remaining_mm_ss(current_seconds: f64, duration_seconds: f64) -> String {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return "\u{2212}0:00".to_string();
    }
    let pos = if current_seconds.is_finite() {
        current_seconds.max(0.0)
    } else {
        0.0
    };
    let remaining = (duration_seconds - pos).max(0.0);
    format!("\u{2212}{}", format_time_mm_ss(remaining))
}

#[cfg(target_os = "windows")]
use crate::common::{apply_win32_topmost_and_taskbar, extract_win32_hwnd};
#[cfg(target_os = "windows")]
use twilight_win32::window_ops::apply_dynamic_island_window_region;

pub const HOST_DYNAMIC_ISLAND_OWNER: &str = "__host__";
pub const DYNAMIC_ISLAND_EDGE_MARGIN: i32 = 12;
pub const DYNAMIC_ISLAND_MORPH_DURATION_MS: f64 = 520.0;
pub const VISUALIZER_BAR_COUNT: usize = 6;

const EXPANDED_FRAME_CQW: f64 = (5.2 + 16.0 + 1.6 + 11.4 + 3.8) + 1.3;
const EXPANDED_PROGRESS_CQW: f64 = 2.4 + 1.9;
const EXPANDED_TIME_GAP_CQW: f64 = 0.7;
const EXPANDED_TIME_TEXT_CQW: f64 = 3.0;
/// Matches the blog's `min(11rem, width * 0.473)` at the default 372px width.
pub const ISLAND_EXPANDED_HEIGHT_CQW: f64 = 47.3;
/// The blog loader appears after a 180ms grace period when buffering persists.
const LOADING_GRACE_MS: u64 = 180;
const ISLAND_LYRIC_PRELUDE: &str = "前奏里，故事正准备开始。";


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandAccentSource {
    #[default]
    Custom,
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandAnchor {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandDisplayTarget {
    #[default]
    MainWindow,
    Primary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandCollapsedContent {
    #[default]
    Artwork,
    Track,
    Lyric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandExpandTrigger {
    #[default]
    Hover,
    Click,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandMotion {
    Off,
    Fast,
    #[default]
    Normal,
    Slow,
}

impl DynamicIslandMotion {
    pub const fn scale(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Fast => 0.65,
            Self::Normal => 1.0,
            Self::Slow => 1.45,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DynamicIslandVisibility {
    #[default]
    Always,
    WhenTrack,
    WhenPlaying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandAppearanceConfig {
    pub background_color: String,
    pub background_opacity: u8,
    pub text_color: String,
    pub accent_color: String,
    pub accent_source: DynamicIslandAccentSource,
    pub visualizer_color: String,
    pub font_scale: u16,
    pub collapsed_radius: i32,
    pub expanded_radius: i32,
    pub audio_reactive: bool,
}

impl Default for DynamicIslandAppearanceConfig {
    fn default() -> Self {
        Self {
            background_color: "#000000".into(),
            background_opacity: 100,
            text_color: "#f4f6ff".into(),
            accent_color: "#ff8fb6".into(),
            accent_source: DynamicIslandAccentSource::Custom,
            visualizer_color: "#f4f6ff".into(),
            font_scale: 100,
            collapsed_radius: 20,
            expanded_radius: 44,
            audio_reactive: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandLayoutConfig {
    pub collapsed_width: i32,
    pub collapsed_height: i32,
    pub expanded_width: i32,
    pub anchor: DynamicIslandAnchor,
    pub offset_x: i32,
    pub offset_y: i32,
    pub display: DynamicIslandDisplayTarget,
}

impl Default for DynamicIslandLayoutConfig {
    fn default() -> Self {
        Self {
            collapsed_width: 212,
            collapsed_height: 40,
            expanded_width: 372,
            anchor: DynamicIslandAnchor::Center,
            offset_x: 0,
            offset_y: 12,
            display: DynamicIslandDisplayTarget::MainWindow,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandComponentsConfig {
    pub collapsed_content: DynamicIslandCollapsedContent,
    pub cover: bool,
    pub visualizer: bool,
    pub lyric: bool,
    pub progress: bool,
    pub time: bool,
    pub favorite: bool,
    pub skip: bool,
    pub volume: bool,
}

impl Default for DynamicIslandComponentsConfig {
    fn default() -> Self {
        Self {
            collapsed_content: DynamicIslandCollapsedContent::Artwork,
            cover: true,
            visualizer: true,
            lyric: true,
            progress: true,
            time: true,
            favorite: true,
            skip: true,
            volume: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandBehaviorConfig {
    pub expand_trigger: DynamicIslandExpandTrigger,
    pub collapse_delay_ms: u32,
    pub motion: DynamicIslandMotion,
    pub visibility: DynamicIslandVisibility,
}

impl Default for DynamicIslandBehaviorConfig {
    fn default() -> Self {
        Self {
            expand_trigger: DynamicIslandExpandTrigger::Hover,
            collapse_delay_ms: 420,
            motion: DynamicIslandMotion::Normal,
            visibility: DynamicIslandVisibility::Always,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandConfig {
    pub appearance: DynamicIslandAppearanceConfig,
    pub layout: DynamicIslandLayoutConfig,
    pub components: DynamicIslandComponentsConfig,
    pub behavior: DynamicIslandBehaviorConfig,
}

impl DynamicIslandConfig {
    /// Clamps every DIY/plugin-supplied parameter to host bounds (`DYNAMIC_ISLAND_LIMITS`).
    pub fn normalized(mut self) -> Self {
        self.appearance.background_color =
            normalize_hex_color(&self.appearance.background_color, "#000000");
        self.appearance.background_opacity = self.appearance.background_opacity.clamp(30, 100);
        self.appearance.text_color = normalize_hex_color(&self.appearance.text_color, "#ffffff");
        self.appearance.accent_color =
            normalize_hex_color(&self.appearance.accent_color, "#ff8fb6");
        self.appearance.visualizer_color =
            normalize_hex_color(&self.appearance.visualizer_color, "#a89de3");
        self.appearance.font_scale = self.appearance.font_scale.clamp(80, 130);
        self.appearance.collapsed_radius = self.appearance.collapsed_radius.clamp(0, 32);
        self.appearance.expanded_radius = self.appearance.expanded_radius.clamp(16, 72);

        self.layout.collapsed_width = self.layout.collapsed_width.clamp(160, 360);
        self.layout.collapsed_height = self.layout.collapsed_height.clamp(36, 64);
        self.layout.expanded_width = self.layout.expanded_width.clamp(360, 560);
        self.layout.offset_x = self.layout.offset_x.clamp(-600, 600);
        self.layout.offset_y = self.layout.offset_y.clamp(0, 200);

        self.behavior.collapse_delay_ms = self.behavior.collapse_delay_ms.min(3_000);
        self
    }

    pub fn resolve_accent_hex(&self, dominant_color: &str, has_track: bool) -> String {
        if self.appearance.accent_source == DynamicIslandAccentSource::Cover
            && has_track
            && is_six_digit_hex(dominant_color)
        {
            dominant_color.to_string()
        } else {
            self.appearance.accent_color.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandLyricLine {
    pub time: Option<f64>,
    pub original: String,
    #[serde(default)]
    pub translation: Option<String>,
    #[serde(default)]
    pub romanization: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DynamicIslandLyricsPayload {
    pub track_id: Option<String>,
    #[serde(default)]
    pub lines: Vec<DynamicIslandLyricLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicIslandCollapsedRect {
    pub x: i32,
    pub width: i32,
    pub height: i32,
    pub radius: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DynamicIslandLayout {
    pub width: i32,
    pub height: i32,
    pub expanded_radius: i32,
    pub collapsed: DynamicIslandCollapsedRect,
}

/// Computes exact expanded (`372×176` default) and collapsed (`212×40` default) layout geometry.
pub fn resolve_dynamic_island_layout(
    config: &DynamicIslandConfig,
    max_width: i32,
) -> DynamicIslandLayout {
    let cfg = config.clone().normalized();
    let width = cfg.layout.expanded_width.min(max_width.max(1)).max(1);
    let text_scale = f64::from(cfg.appearance.font_scale) / 100.0;
    let progress = cfg.components.progress;
    let time = cfg.components.time;
    let height_cqw = EXPANDED_FRAME_CQW
        + if progress { EXPANDED_PROGRESS_CQW } else { 0.0 }
        + if progress && time {
            EXPANDED_TIME_GAP_CQW + EXPANDED_TIME_TEXT_CQW * text_scale
        } else {
            0.0
        };
    let height = ((f64::from(width) * height_cqw) / 100.0).round() as i32;

    let collapsed_width = cfg.layout.collapsed_width.min(width);
    let collapsed_height = cfg.layout.collapsed_height.min(height);
    let collapsed_x = match cfg.layout.anchor {
        DynamicIslandAnchor::Left => 0,
        DynamicIslandAnchor::Right => width - collapsed_width,
        DynamicIslandAnchor::Center => ((f64::from(width - collapsed_width)) / 2.0).round() as i32,
    };

    DynamicIslandLayout {
        width,
        height,
        expanded_radius: cfg.appearance.expanded_radius.min(height / 2),
        collapsed: DynamicIslandCollapsedRect {
            x: collapsed_x,
            width: collapsed_width,
            height: collapsed_height,
            radius: cfg.appearance.collapsed_radius.min(collapsed_height / 2),
        },
    }
}

/// Places the always-expanded Dynamic Island window relative to `display` bounds.
pub fn resolve_dynamic_island_window_bounds(
    config: &DynamicIslandConfig,
    layout: &DynamicIslandLayout,
    display: LogicalRect,
) -> LogicalRect {
    let cfg = config.clone().normalized();
    let base_x = match cfg.layout.anchor {
        DynamicIslandAnchor::Left => display.x + DYNAMIC_ISLAND_EDGE_MARGIN,
        DynamicIslandAnchor::Right => {
            display.x + display.width - layout.width - DYNAMIC_ISLAND_EDGE_MARGIN
        }
        DynamicIslandAnchor::Center => display.x + (display.width - layout.width) / 2,
    };
    let min_x = display.x;
    let max_x = (display.x + display.width - layout.width).max(min_x);
    let max_y = (display.y + display.height - layout.height).max(display.y);
    LogicalRect::new(
        (base_x + cfg.layout.offset_x).clamp(min_x, max_x),
        (display.y + cfg.layout.offset_y).min(max_y),
        layout.width,
        layout.height,
    )
}

/// Visibility predicate (`shouldShowDynamicIsland`); expanded cards never vanish under cursor.
pub fn should_show_dynamic_island(
    config: &DynamicIslandConfig,
    state: &MiniPlayerStateSnapshot,
    expanded: bool,
) -> bool {
    if expanded {
        return true;
    }
    match config.behavior.visibility {
        DynamicIslandVisibility::Always => true,
        DynamicIslandVisibility::WhenTrack => state.track.is_some(),
        DynamicIslandVisibility::WhenPlaying => {
            state.track.is_some() && (state.is_playing || state.is_loading)
        }
    }
}

/// Computes `raw^0.58` bar height ratio and `0.24 + level * 0.76` bar opacity (`useIslandVisualizer.ts`).
pub fn island_visualizer_bar(raw_level: f32) -> (f32, f32) {
    let clamped = if raw_level.is_finite() {
        raw_level.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let level = clamped.powf(0.58);
    let opacity = 0.24 + level * 0.76;
    (level, opacity)
}

/// Computes normalized RMS energy `[0.0, 1.0]` across the 6 bars (`useIslandVisualizer.ts`).
pub fn island_visualizer_energy(bars: &[f32; VISUALIZER_BAR_COUNT]) -> f32 {
    let sum_sq: f32 = bars
        .iter()
        .map(|&v| {
            let c = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            };
            c * c
        })
        .sum();
    (sum_sq / VISUALIZER_BAR_COUNT as f32)
        .sqrt()
        .clamp(0.0, 1.0)
}

/// Evaluates interpolated morph bounds between collapsed pill and expanded deck at `t` in `[0, 1]`.
pub fn interpolate_island_surface_rect(
    layout: &DynamicIslandLayout,
    t: f32,
) -> (f32, f32, f32, f32) {
    let eased = CubicBezier {
        x1: 0.22,
        y1: 1.0,
        x2: 0.36,
        y2: 1.0,
    }
    .sample(t);
    island_surface_at(layout, eased)
}

fn island_surface_at(layout: &DynamicIslandLayout, progress: f32) -> (f32, f32, f32, f32) {
    let lerp = |a: f32, b: f32| a + (b - a) * progress;
    let x = lerp(layout.collapsed.x as f32, 0.0);
    let w = lerp(layout.collapsed.width as f32, layout.width as f32);
    let h = lerp(layout.collapsed.height as f32, layout.height as f32);
    let r = lerp(
        layout.collapsed.radius as f32,
        layout.expanded_radius as f32,
    );
    (x, w, h, r)
}

/// Manages exclusive ownership (`__host__` or a single `ui:overlay` plugin ID).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DynamicIslandOwnership {
    pub active_owner_id: Option<String>,
    pub config_owner_id: Option<String>,
}

impl DynamicIslandOwnership {
    /// Attempts to claim Dynamic Island ownership. Host can always preempt; plugins require idle
    /// ownership or matching active ID.
    pub fn acquire(&mut self, requester: &str) -> bool {
        if requester == HOST_DYNAMIC_ISLAND_OWNER
            || self
                .active_owner_id
                .as_deref()
                .is_none_or(|cur| cur == requester)
        {
            self.active_owner_id = Some(requester.to_string());
            true
        } else {
            false
        }
    }

    pub fn release(&mut self, requester: &str) -> bool {
        if self.active_owner_id.as_deref() == Some(requester) {
            self.active_owner_id = None;
            true
        } else {
            false
        }
    }

    /// Returns `true` when switching to a different plugin whose config should reset to defaults.
    pub fn should_reset_config_for(&mut self, requester: &str) -> bool {
        let reset = self.config_owner_id.as_deref() != Some(requester);
        self.config_owner_id = Some(requester.to_string());
        reset
    }
}

#[derive(Clone, Default)]
pub struct DynamicIslandCallbacks {
    pub on_command: Option<MiniPlayerCommandCallback>,
    pub on_expanded_changed: Option<Arc<dyn Fn(bool) + Send + Sync>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IslandFocusTarget {
    Summary,
    VolumeButton,
}

/// Always-expanded GPUI Dynamic Island view & Win32 region morph controller.
pub struct DynamicIslandWindow {
    pub config: DynamicIslandConfig,
    pub state: MiniPlayerStateSnapshot,
    pub state_received_at_ms: u64,
    pub lyrics: DynamicIslandLyricsPayload,
    pub display_bounds: LogicalRect,
    pub ownership: DynamicIslandOwnership,
    pub expanded: bool,
    pub morph_progress: f32,
    morph_started_at: Option<Instant>,
    motion: motion::Motion,
    #[cfg(feature = "visual-tests")]
    capture_clock: Option<Instant>,
    collapse_deadline: Option<Instant>,
    pointer_inside: bool,
    keyboard_focus: Option<gpui::FocusHandle>,
    seek_focus: Option<gpui::FocusHandle>,
    volume_focus: Option<gpui::FocusHandle>,
    summary_focus: Option<gpui::FocusHandle>,
    volume_button_focus: Option<gpui::FocusHandle>,
    focus_listeners_installed: bool,
    focus_guard: bool,
    pending_focus: Option<IslandFocusTarget>,
    prelude_lyric: DynamicIslandLyricLine,
    seek_dragging: bool,
    volume_dragging: bool,
    pub volume_menu_open: bool,
    pub volume_before_mute: f64,
    wave_view: IslandWaveView,
    pub progress_smoother: SmoothedValue,
    last_frame_instant: Instant,
    shape_transition: DynamicIslandShapeTransition,
    #[cfg(unix)]
    input_region: crate::unix_overlay::InputRegion,
    #[cfg(target_os = "macos")]
    pointer_gate: crate::common::FrameRefreshGate,
    #[cfg(target_os = "windows")]
    last_applied_rgn: Option<(i32, i32, i32, i32, bool)>,
    #[cfg(target_os = "windows")]
    win32_styled: bool,
    #[cfg(target_os = "windows")]
    client_inset: Option<(u32, i32)>,
    loading_started_at: Option<Instant>,
    pub callbacks: DynamicIslandCallbacks,
}

impl DynamicIslandWindow {
    /// Pins the existing production transition clocks for same-time visual captures.
    #[cfg(feature = "visual-tests")]
    pub fn capture_motion_at(&mut self, now: Instant) -> serde_json::Value {
        self.capture_clock = Some(now);
        serde_json::to_value(self.motion.pose(now)).expect("finite island motion")
    }
    pub fn new(
        config: DynamicIslandConfig,
        display_bounds: LogicalRect,
        callbacks: DynamicIslandCallbacks,
    ) -> Self {
        Self {
            config: config.normalized(),
            state: MiniPlayerStateSnapshot::default(),
            state_received_at_ms: 0,
            lyrics: DynamicIslandLyricsPayload::default(),
            display_bounds,
            ownership: DynamicIslandOwnership::default(),
            expanded: false,
            morph_progress: 0.0,
            morph_started_at: None,
            motion: motion::Motion::new(Instant::now()),
            #[cfg(feature = "visual-tests")]
            capture_clock: None,
            collapse_deadline: None,
            pointer_inside: false,
            keyboard_focus: None,
            seek_focus: None,
            volume_focus: None,
            summary_focus: None,
            volume_button_focus: None,
            focus_listeners_installed: false,
            focus_guard: false,
            pending_focus: None,
            prelude_lyric: DynamicIslandLyricLine {
                time: Some(0.0),
                original: ISLAND_LYRIC_PRELUDE.to_string(),
                translation: None,
                romanization: None,
            },
            seek_dragging: false,
            volume_dragging: false,
            volume_menu_open: false,
            volume_before_mute: 0.72,
            wave_view: IslandWaveView::default(),
            progress_smoother: SmoothedValue::for_progress(0.0),
            last_frame_instant: Instant::now(),
            shape_transition: DynamicIslandShapeTransition::default(),
            #[cfg(unix)]
            input_region: Default::default(),
            #[cfg(target_os = "macos")]
            pointer_gate: Default::default(),
            #[cfg(target_os = "windows")]
            last_applied_rgn: None,
            #[cfg(target_os = "windows")]
            win32_styled: false,
            #[cfg(target_os = "windows")]
            client_inset: None,
            loading_started_at: None,
            callbacks,
        }
    }

    pub fn window_options(
        config: &DynamicIslandConfig,
        display_bounds: LogicalRect,
    ) -> WindowOptions {
        let layout = resolve_dynamic_island_layout(
            config,
            display_bounds.width - DYNAMIC_ISLAND_EDGE_MARGIN * 2,
        );
        let bounds = resolve_dynamic_island_window_bounds(config, &layout, display_bounds);
        let mut options =
            companion_popup_window_options(bounds, false, None, false, true, "dynamic-island");
        // The island is a never-focused overlay driven by `request_animation_frame`.
        // GPUI's default intervals would otherwise cap it to ~30 fps while the game
        // or another app owns focus; leave cadence entirely to the platform frame source.
        options.inactive_frame_interval = None;
        options.low_power_frame_interval = None;
        options.thermal_frame_interval = None;
        #[cfg(unix)]
        let options = crate::unix_overlay::options(options, true, false);
        options
    }

    pub fn current_layout(&self) -> DynamicIslandLayout {
        resolve_dynamic_island_layout(
            &self.config,
            self.display_bounds.width - DYNAMIC_ISLAND_EDGE_MARGIN * 2,
        )
    }

    pub fn window_bounds(&self) -> LogicalRect {
        let layout = self.current_layout();
        resolve_dynamic_island_window_bounds(&self.config, &layout, self.display_bounds)
    }

    pub fn set_state(&mut self, next: MiniPlayerStateSnapshot, now_ms: u64) {
        let mut next = next.normalized();
        if self.seek_dragging {
            next.current_time = self.state.current_time;
        }
        if self.volume_dragging {
            next.volume = self.state.volume;
        }
        let was_loading = self.state.is_loading;
        self.wave_view.sync_cover(next.track.as_ref().and_then(|track| {
            track.cover.as_deref().or(track.cover_source.as_deref())
        }));
        self.state = next;
        self.state_received_at_ms = now_ms;
        if self.state.is_loading {
            if !was_loading || self.loading_started_at.is_none() {
                self.loading_started_at = Some(Instant::now());
            }
        } else {
            self.loading_started_at = None;
        }
        if self.state.volume > 0.0 {
            self.volume_before_mute = self.state.volume;
        }
        let pct = self.progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
    }

    /// Stores the latest six energy accumulators for the Apple-like wave chain.
    pub fn set_wave_energies(&mut self, energies: &[f32]) -> bool {
        self.wave_view.set_band_energies(energies)
    }

    /// Backward-compatible alias; values are treated as spectrum band accumulators.
    pub fn set_visualizer_bars(&mut self, raw_bars: &[f32]) -> bool {
        self.set_wave_energies(raw_bars)
    }

    pub fn set_expanded(&mut self, next: bool, now: Instant) {
        self.collapse_deadline = None;
        self.pending_focus = None;
        if self.expanded == next {
            return;
        }
        self.expanded = next;
        if !next {
            self.volume_menu_open = false;
            self.seek_dragging = false;
            self.volume_dragging = false;
        }
        let scale = self.config.behavior.motion.scale();
        self.shape_transition.set_expanded(next, scale);
        self.motion.target(next, scale, now);
        if scale <= 0.0 {
            self.morph_progress = if next { 1.0 } else { 0.0 };
            self.morph_started_at = None;
        } else {
            self.morph_started_at = Some(now);
        }
        if let Some(cb) = &self.callbacks.on_expanded_changed {
            cb(next);
        }
    }

    pub fn on_pointer_hover(&mut self, hovering: bool, now: Instant) {
        // GPUI events and Win32 polling share one edge detector. Escape must
        // remain effective until the pointer actually leaves and re-enters.
        if self.pointer_inside == hovering {
            return;
        }
        self.pointer_inside = hovering;
        if self.config.behavior.expand_trigger != DynamicIslandExpandTrigger::Hover {
            return;
        }
        if hovering {
            self.collapse_deadline = None;
            if !self.expanded {
                self.set_expanded(true, now);
            }
        } else if self.expanded && !self.volume_menu_open {
            let delay = Duration::from_millis(u64::from(self.config.behavior.collapse_delay_ms));
            self.collapse_deadline = Some(now + delay);
        }
    }

    /// Advances island motion, the collapse deadline, the progress smoother, and
    /// the audio wave spring; returns whether another frame should be requested.
    pub fn tick(&mut self, now: Instant, now_ms: u64) -> bool {
        if let Some(deadline) = self.collapse_deadline
            && now >= deadline
        {
            self.collapse_deadline = None;
            if self.config.behavior.expand_trigger == DynamicIslandExpandTrigger::Hover
                && !self.volume_menu_open
            {
                self.set_expanded(false, now);
            }
        }

        // Expanded-but-idle and paused states do not need continuous redraws.
        // Playing keeps the progress bar and clock moving; every other animated
        // channel below opts itself in only while it is actually changing.
        let mut animating = self.collapse_deadline.is_some()
            || self.state.is_playing
            || self.state.is_loading;

        self.morph_progress = self.motion.pose(now).surface;
        if self.motion.active(now) {
            animating = true;
        } else {
            self.morph_started_at = None;
        }

        let dt_ms = now
            .duration_since(self.last_frame_instant)
            .as_secs_f64()
            .clamp(0.0, 0.25)
            * 1000.0;
        self.last_frame_instant = now;
        let pct = self.progress_percent(now_ms);
        self.progress_smoother.set_target(pct, true);
        if self.progress_smoother.step(dt_ms, true) {
            animating = true;
        }
        let wave_live = self.config.components.visualizer
            && self.config.appearance.audio_reactive
            && self.state.is_playing;
        if self.wave_view.tick((dt_ms / 1000.0) as f32, self.state.is_playing) && wave_live {
            animating = true;
        }
        animating
    }

    pub fn active_lyric(&self, time_sec: f64) -> Option<&DynamicIslandLyricLine> {
        // An async lyric read belongs to the displayed track. A clock update
        // must never render the previous song's text while the next read runs.
        let track = self.state.track.as_ref()?;
        if self.lyrics.track_id.as_deref() != Some(track.id.as_str()) {
            return None;
        }
        let mut earliest: Option<f64> = None;
        let mut best: Option<(f64, &DynamicIslandLyricLine)> = None;
        for line in &self.lyrics.lines {
            let Some(time) = line.time.filter(|time| time.is_finite()) else {
                continue;
            };
            earliest = Some(earliest.map_or(time, |current| current.min(time)));
            if time <= time_sec
                && best.is_none_or(|(best_time, _)| time >= best_time)
            {
                best = Some((time, line));
            }
        }
        // Before the first timestamped line (or when the lyric file has no
        // timestamped lines at all) the blog keeps its prelude copy visible.
        if earliest.is_none_or(|earliest| time_sec < earliest) {
            return Some(&self.prelude_lyric);
        }
        best.map(|(_, line)| line)
    }

    fn progress_percent(&self, now_ms: u64) -> f64 {
        if self.state.duration <= 0.0 {
            return 0.0;
        }
        let pos = self.playback_position(now_ms);
        ((pos / self.state.duration) * 100.0).clamp(0.0, 100.0)
    }

    fn playback_position(&self, now_ms: u64) -> f64 {
        if self.seek_dragging {
            self.state.current_time
        } else {
            self.state
                .estimate_playback_time(now_ms, self.state_received_at_ms)
        }
    }

    fn scrub_seek(&mut self, percent: f64, committed: bool, now_ms: u64) {
        self.seek_dragging = !committed;
        let seconds = ((percent * self.state.duration / 100.0 * 10.0).round() / 10.0)
            .clamp(0.0, self.state.duration.max(0.0));
        let changed = (seconds - self.state.current_time).abs() > 1e-7;
        self.state.current_time = seconds;
        self.state.captured_at_ms = Some(now_ms);
        self.state_received_at_ms = now_ms;
        self.progress_smoother
            .snap_to(if self.state.duration > 0.0 {
                seconds / self.state.duration * 100.0
            } else {
                0.0
            });
        if changed {
            self.emit_command(MiniPlayerCommand::Seek { value: seconds });
        }
    }

    fn scrub_volume(&mut self, percent: f64, committed: bool) {
        self.volume_dragging = !committed;
        let volume = (percent.round() / 100.0).clamp(0.0, 1.0);
        let changed = (volume - self.state.volume).abs() > 1e-7;
        self.state.volume = volume;
        if volume > 0.0 {
            self.volume_before_mute = volume;
        }
        if changed {
            self.emit_command(MiniPlayerCommand::SetVolume { value: volume });
        }
    }

    fn restart_playback(&mut self, now_ms: u64) {
        self.seek_dragging = false;
        self.state.current_time = 0.0;
        self.state.captured_at_ms = Some(now_ms);
        self.state_received_at_ms = now_ms;
        self.progress_smoother.snap_to(0.0);
        self.emit_command(MiniPlayerCommand::Seek { value: 0.0 });
        if !self.state.is_playing && self.state.track.is_some() {
            self.emit_command(MiniPlayerCommand::Play);
        }
    }

    fn forward_playback(&mut self, now_ms: u64) {
        self.seek_dragging = false;
        let base = self.playback_position(now_ms).max(0.0);
        let duration = self.state.duration;
        let has_duration = duration.is_finite() && duration > 0.0;
        let target = if has_duration {
            (base + 10.0).min(duration)
        } else {
            base + 10.0
        };
        let changed = (target - self.state.current_time).abs() > 1e-7;
        self.state.current_time = target;
        self.state.captured_at_ms = Some(now_ms);
        self.state_received_at_ms = now_ms;
        self.progress_smoother.snap_to(if has_duration {
            target / duration * 100.0
        } else {
            0.0
        });
        if changed {
            self.emit_command(MiniPlayerCommand::Seek { value: target });
        }
    }

    fn emit_command(&self, cmd: MiniPlayerCommand) {
        if let Some(cb) = &self.callbacks.on_command {
            cb(cmd);
        }
    }

    /// Polls the OS cursor while the island is expanded. GPUI stops delivering
    /// `on_hover` edge events once the popup window resizes, so the blog's
    /// pointerleave auto-collapse is driven here from the real screen cursor.
    #[cfg(target_os = "windows")]
    fn sync_pointer_from_cursor(&mut self, window: &Window, now: Instant) {
        use windows::Win32::{
            Foundation::POINT,
            Graphics::Gdi::ScreenToClient,
            UI::WindowsAndMessaging::GetCursorPos,
        };
        let Some(hwnd) = extract_win32_hwnd(window) else {
            return;
        };
        let mut cursor = POINT::default();
        let ok = unsafe {
            GetCursorPos(&mut cursor).is_ok() && ScreenToClient(hwnd, &mut cursor).as_bool()
        };
        if !ok {
            return;
        }
        let scale = window.scale_factor().max(0.5);
        let x = cursor.x as f32 / scale;
        let y = cursor.y as f32 / scale;
        let layout = self.current_layout();
        let pose = self.motion.pose(now);
        let (card_x, card_w, card_h, _) = island_surface_at(&layout, pose.surface);
        let inside = x >= card_x && x <= card_x + card_w && y >= 0.0 && y <= card_h;
        self.on_pointer_hover(inside, now);
    }

    /// Synchronizes Win32 `SetWindowRgn` (DPI-scaled physical pixels, with 520ms square-AA guard)
    /// and topmost tool style without triggering re-entrant `WM_SIZE` during GPUI `render()`.
    #[cfg(target_os = "windows")]
    pub fn sync_native_win32(&mut self, window: &Window) {
        let Some(hwnd) = extract_win32_hwnd(window) else {
            return;
        };
        if !self.win32_styled {
            let _ = apply_win32_topmost_and_taskbar(hwnd, true, false);
            self.win32_styled = true;
        }
        let scale = window.scale_factor().max(0.5);
        let layout = self.current_layout();
        let square = self.shape_transition.should_use_square_corners();
        let (x_off, w, h, r) = if self.expanded || self.morph_started_at.is_some() {
            (0, layout.width, layout.height, layout.expanded_radius)
        } else {
            (
                layout.collapsed.x,
                layout.collapsed.width,
                layout.collapsed.height,
                layout.collapsed.radius,
            )
        };
        // GPUI's layout origin is the client-area origin, inset from GetWindowRect's
        // outer transparent frame. SetWindowRgn uses outer-window coordinates, so the
        // inset is measured once per scale factor and reused on every rendered frame.
        let scale_bits = scale.to_bits();
        if self.client_inset.is_none_or(|(bits, _)| bits != scale_bits) {
            use windows::Win32::{
                Foundation::{POINT, RECT},
                Graphics::Gdi::ClientToScreen,
                UI::WindowsAndMessaging::GetWindowRect,
            };
            let mut outer = RECT::default();
            let mut origin = POINT::default();
            let measured = unsafe {
                GetWindowRect(hwnd, &mut outer).is_ok()
                    && ClientToScreen(hwnd, &mut origin).as_bool()
            };
            if measured {
                self.client_inset = Some((scale_bits, origin.x - outer.left));
            }
        }
        let px_x = (x_off as f32 * scale).round() as i32
            + self.client_inset.map_or(0, |(_, inset)| inset);
        let px_w = (w as f32 * scale).round().max(1.0) as i32;
        let px_h = (h as f32 * scale).round().max(1.0) as i32;
        let px_r = (r as f32 * scale).round().max(0.0) as i32;
        let key = (px_x, px_w, px_h, px_r, square);
        if self.last_applied_rgn != Some(key) {
            let _ = apply_dynamic_island_window_region(hwnd, px_x, px_w, px_h, px_r, square);
            self.last_applied_rgn = Some(key);
        }
    }

}

impl Render for DynamicIslandWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use twilight_ui::l;
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let keyboard_focus = self
            .keyboard_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let seek_focus = self
            .seek_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let summary_focus = self
            .summary_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let volume_button_focus = self
            .volume_button_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        if !self.focus_listeners_installed {
            self.focus_listeners_installed = true;
            let root_focus = keyboard_focus.clone();
            cx.on_focus_in(&keyboard_focus, window, move |this, window, cx| {
                if this.focus_guard {
                    return;
                }
                if window.focused(cx).as_ref() == Some(&root_focus) {
                    return;
                }
                if !this.expanded {
                    this.set_expanded(true, Instant::now());
                    cx.notify();
                }
            })
            .detach();
            cx.on_focus_out(&keyboard_focus, window, |this, _event, _window, cx| {
                if this.expanded {
                    this.set_expanded(false, Instant::now());
                    cx.notify();
                }
            })
            .detach();
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.expanded {
                    this.set_expanded(false, Instant::now());
                    cx.notify();
                }
            })
            .detach();
        }
        if window.focused(cx).is_none() {
            window.focus(&keyboard_focus, cx);
        }
        let now = Instant::now();
        #[cfg(feature = "visual-tests")]
        let now = self.capture_clock.unwrap_or(now);
        if !self.config.components.volume && self.volume_menu_open {
            self.volume_menu_open = false;
            self.volume_dragging = false;
        }
        #[cfg(target_os = "windows")]
        self.sync_pointer_from_cursor(window, now);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let animating = self.tick(now, now_ms);
        #[cfg(target_os = "windows")]
        self.sync_native_win32(window);
        if self.config.components.visualizer && self.config.appearance.audio_reactive {
            self.wave_view.load_palette(window, cx);
        }
        #[cfg(feature = "visual-tests")]
        let animating = animating && self.capture_clock.is_none();
        if animating {
            // Follow GPUI's platform frame source (vsync) instead of a fixed 16ms
            // timer, so animation cadence is limited only by the display. The
            // callback re-notifies this root view for the next presented frame.
            window.request_animation_frame();
        }

        let layout = self.current_layout();
        let pose = self.motion.pose(now);
        {
            let focused = window.focused(cx);
            if self.expanded {
                let summary_hidden = pose.summary_alpha <= 0.001
                    && self
                        .summary_focus
                        .as_ref()
                        .is_some_and(|handle| focused.as_ref() == Some(handle));
                let volume_slider_hidden = !self.volume_menu_open
                    && self
                        .volume_focus
                        .as_ref()
                        .is_some_and(|handle| focused.as_ref() == Some(handle));
                if summary_hidden || volume_slider_hidden {
                    window.focus(&keyboard_focus, cx);
                }
            } else if pose.panel_alpha <= 0.001
                && let Some(current) = focused.as_ref()
                && current != &keyboard_focus
                && self.summary_focus.as_ref() != Some(current)
            {
                window.focus(&keyboard_focus, cx);
            }
        }
        let (card_x, card_w, card_h, card_r) = island_surface_at(&layout, pose.surface);
        #[cfg(unix)]
        {
            use crate::unix_overlay::Input;
            let rect = LogicalRect::new(card_x.round() as i32, 0, card_w.round() as i32, card_h.round() as i32);
            self.input_region.apply(window, Input::Rounded(rect, card_r.round() as i32));
            #[cfg(target_os = "macos")]
            if !animating && window.is_visible() {
                // AppKit stops delivering enter events while ignoresMouseEvents is set.
                crate::common::schedule_gpui_refresh_tick(&self.pointer_gate, Duration::from_millis(60), cx,
                    |_, _, _| {}, window);
            }
        }
        // The blog sizes everything in `--cqw`, the island's own width / 100.
        let cqw = f64::from(layout.width.max(1)) / 100.0;
        let now = Instant::now();
        let loading_visible = self.state.is_loading
            && self.loading_started_at.is_none_or(|started| {
                now.saturating_duration_since(started)
                    >= Duration::from_millis(LOADING_GRACE_MS)
            });
        let bg_alpha = f32::from(self.config.appearance.background_opacity) / 100.0;
        let bg_start = css_to_hsla(&self.config.appearance.background_color, bg_alpha);
        let text_col = css_to_hsla(&self.config.appearance.text_color, 1.0);
        let vis_col = css_to_hsla(&self.config.appearance.visualizer_color, 1.0);
        let accent_col = css_to_hsla(&self.config.resolve_accent_hex(
            &self.state.dominant_color, self.state.track.is_some(),
        ), 1.0);
        let font_scale = f32::from(self.config.appearance.font_scale) / 100.;

        let text_strong = text_col;
        let text_dim = text_col.opacity(0.58);
        let text_faint = text_col.opacity(0.54);
        let track_weak = Hsla::from(css_to_hsla("#242427", 1.0));
        let track_fill = Hsla::from(css_to_hsla("#dedee2", 1.0));

        let pos_s = self.playback_position(now_ms);
        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| l(locale, "暂无播放", "Nothing playing").into());
        let artist = self
            .state
            .track
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| "Twilight Echo".into());
        let active_lyric = self.active_lyric(pos_s);
        let lyric_text = active_lyric
            .map(|l| l.original.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if self.state.track.is_some() {
                    ISLAND_LYRIC_PRELUDE
                } else {
                    ""
                }
            })
            .to_string();
        let status_text = if self.state.is_loading {
            l(locale, "正在载入", "Loading").to_owned()
        } else {
            String::new()
        };
        let cover_src = self
            .state
            .track
            .as_ref()
            .and_then(|t| t.cover.clone().or_else(|| t.cover_source.clone()));

        let artwork = |size: f32, radius: f32| {
            if let Some(src) = cover_src.clone().filter(|s| !s.is_empty()) {
                CoverImg::new(Some(src), px(size), px(radius)).into_any_element()
            } else {
                let glyph = (size * 0.42).clamp(9.0, 24.0);
                div()
                    .flex_none()
                    .size(px(size))
                    .rounded(px(radius))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(css_to_hsla("#27242b", 1.), 0.),
                        linear_color_stop(css_to_hsla("#101014", 1.), 1.),
                    ))
                    .text_color(text_col.opacity(0.76))
                    .text_size(px(glyph))
                    .line_height(px(glyph))
                    .child("♪")
                    .into_any_element()
            }
        };

        let wave_live = self.config.components.visualizer
            && self.config.appearance.audio_reactive
            && self.state.is_playing;

        let mut surface = div()
            .id("dynamic-island-surface")
            .role(gpui::Role::Group)
            .aria_label(l(locale, "灵动岛", "Dynamic Island"))
            .absolute()
            .left(px(card_x))
            .top(px(0.0))
            .w(px(card_w))
            .h(px(card_h))
            .rounded(px(card_r))
            .bg(bg_start)
            .text_color(text_col)
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.on_pointer_hover(*hovered, Instant::now());
                cx.notify();
            }))
            .on_mouse_down_out(cx.listener(
                |this, _event: &gpui::MouseDownEvent, _window, cx| {
                    if this.expanded {
                        this.set_expanded(false, Instant::now());
                        cx.notify();
                    }
                },
            ))
            .child(
                gpui::canvas(
                    |b, _, _| b,
                    |b, _, _, cx| {
                        twilight_ui::audit::record("site-island".into(), vec![b], cx);
                    },
                )
                .absolute()
                .inset_0(),
            );

        // The blog frames the open card with a two-pixel hairline ring, set two
        // pixels outside the shell and cut back out with an inner pillow ring.
        let ring_alpha = pose.panel_alpha.clamp(0.0, 1.0);
        if ring_alpha > 0.001 {
            surface = surface.child(
                div()
                    .absolute()
                    .left(px(-2.))
                    .top(px(-2.))
                    .w(px(card_w + 4.))
                    .h(px(card_h + 4.))
                    .rounded(px(card_r + 2.))
                    .border_2()
                    .border_color(text_col.opacity(0.10 * ring_alpha)),
            );
            surface = surface.child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top(px(2.))
                    .w(px((card_w - 4.).max(0.)))
                    .h(px((card_h - 4.).max(0.)))
                    .rounded(px((card_r - 2.).max(0.)))
                    .border_2()
                    .border_color(css_to_hsla(&self.config.appearance.background_color, ring_alpha)),
            );
        }

        if pose.summary_alpha > 0.001 {
            let components = self.config.components;
            let show_copy = !components.cover
                || components.collapsed_content != DynamicIslandCollapsedContent::Artwork;
            let summary_title = match components.collapsed_content {
                DynamicIslandCollapsedContent::Lyric if !lyric_text.is_empty() => lyric_text.clone(),
                _ => title.clone(),
            };
            let summary_scale = 1. - 0.02 * pose.summary_transform;
            let summary_w = card_w;
            let summary_h = card_h;
            let mini_art = 26.0 * summary_scale;
            surface = surface.child(
                div()
                    .id("island-summary")
                    .absolute()
                    .left(px(summary_w * (1. - summary_scale) * 0.5))
                    .top(px(-6. * pose.summary_transform
                        + summary_h * (1. - summary_scale) * 0.5))
                    .opacity(pose.summary_alpha)
                    .role(gpui::Role::Button)
                    .aria_label(if locale.is_en() {
                        format!("Open {title} player")
                    } else {
                        format!("展开 {title} 的播放器")
                    })
                    .aria_expanded(self.expanded)
                    .track_focus(&summary_focus)
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_2().border_color(vis_col))
                    .when(!self.expanded, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.set_expanded(true, Instant::now());
                            cx.notify();
                        }))
                    })
                    .w(px(summary_w * summary_scale))
                    .h(px(summary_h * summary_scale))
                    .px(px(9.6 * summary_scale))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0 * summary_scale))
                    .when(self.config.components.cover, |d| {
                        d.child(artwork(mini_art, 6.0 * summary_scale))
                    })
                    .when(show_copy, |d| {
                        let scale = font_scale * summary_scale;
                        // Fade the compact text before it crosses the incoming heading.
                        let copy_alpha = (1. - 2. * pose.summary_transform).clamp(0., 1.);
                        d.child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .opacity(copy_alpha)
                                .child(tracked_text::label(
                                    "island-summary-title", summary_title, 11. * scale, 13. * scale,
                                    FontWeight(650.), 0., text_strong,
                                ))
                                .child(tracked_text::label(
                                    "island-summary-artist", artist.clone(), 9. * scale, 11. * scale,
                                    FontWeight(500.), 0., text_dim,
                                )),
                        )
                    })
                    .when(wave_live, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_end()
                                .w(px(22.0 * summary_scale))
                                .h(px(20.0 * summary_scale))
                                .child(self.wave_view.render_bars(
                                    22.0 * summary_scale,
                                    18.0 * summary_scale,
                                    vis_col,
                                    0.78,
                                )),
                        )
                    })
                    .child(
                        gpui::canvas(
                            |b, _, _| b,
                            |b, _, _, cx| {
                                twilight_ui::audit::record("island-summary".into(), vec![b], cx);
                                twilight_ui::audit::record("site-island-toggle".into(), vec![b], cx);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        if pose.panel_alpha > 0.001 {
            let panel_scale = 0.985 + 0.015 * pose.panel_transform;
            let cqw = cqw * f64::from(panel_scale);
            // The blog composes the expanded card on a 100cqw grid:
            // 5.2/6.2/3.8/5.2 padding, 16cqw heading, 4.3cqw timeline plus labels,
            // 1.6+11.4cqw actions; the remaining 1.3cqw is breathing room.
            let lib_art = (16.0 * cqw) as f32;
            let wave_w = (6.4 * cqw) as f32;
            let wave_h = (7.0 * cqw) as f32;
            let action_sz = (11.4 * cqw) as f32;
            let play_w = (8.8 * cqw) as f32;
            let play_h = (10.6 * cqw) as f32;
            let pct = self.progress_smoother.value();
            let duration = self.state.duration.max(0.0);
            let play_disabled = self.state.track.is_none() || self.state.is_loading;

            let has_lyric = self.config.components.lyric && !lyric_text.is_empty();
            let mut heading = div()
                .w_full()
                .h(px(lib_art))
                .flex()
                .items_center()
                .gap(px((4.4 * cqw) as f32));
            if self.config.components.cover {
                let scale = 0.86 + 0.14 * pose.artwork_transform;
                let offset = lib_art * (1. - scale) * 0.5;
                heading = heading.child(
                    div()
                        .relative()
                        .size(px(lib_art))
                        .flex_none()
                        .opacity(pose.artwork_alpha)
                        .child(
                            div()
                                .absolute()
                                .left(px(offset))
                                .top(px(offset))
                                .child(artwork(lib_art * scale, (3.2 * cqw) as f32 * scale)),
                        ),
                );
            }
            let mut copy = div()
                .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("island-copy".into(), b, cx))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px((0.4 * cqw) as f32))
                .child(tracked_text::label(
                    "island-title",
                    title.clone(),
                    16. * font_scale,
                    18. * font_scale,
                    FontWeight(720.),
                    0.,
                    text_strong,
                ))
                .child(tracked_text::label(
                    "island-artist",
                    artist.clone(),
                    12.5 * font_scale,
                    14. * font_scale,
                    FontWeight(560.),
                    0.,
                    text_dim,
                ));
            if has_lyric {
                copy = copy.child(tracked_text::label(
                    "island-lyric",
                    lyric_text.clone(),
                    11.5 * font_scale,
                    12.5 * font_scale,
                    FontWeight(600.),
                    0.,
                    text_faint,
                ));
            }
            if !status_text.is_empty() && !has_lyric {
                copy = copy.child(tracked_text::label(
                    "island-status",
                    status_text.clone(),
                    10.5 * font_scale,
                    12. * font_scale,
                    FontWeight(650.),
                    0.02,
                    text_faint,
                ));
            }
            heading = heading.child(copy);
            if self.config.components.visualizer {
                let wave_alpha = if wave_live { 1.0 } else { 0.0 };
                heading = heading.child(
                    div()
                        .w(px(wave_w))
                        .h(px(wave_h))
                        .flex_none()
                        .opacity(wave_alpha)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.wave_view.render_bars(wave_w, wave_h, vis_col, 0.84)),
                );
            }

            let mut deck = div()
                .absolute()
                .left(px((card_w - layout.width.max(1) as f32 * panel_scale) * 0.5))
                .top(px((card_h - layout.height.max(1) as f32 * panel_scale) * 0.5
                    + 7.0 * (1. - pose.panel_transform)))
                .w(px(layout.width.max(1) as f32 * panel_scale))
                .h(px(layout.height.max(1) as f32 * panel_scale))
                .opacity(pose.panel_alpha)
                .when(!self.expanded, |d| {
                    d.capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .capture_any_mouse_up(|_, _, cx| cx.stop_propagation())
                })
                .pt(px(if self.expanded {
                    (5.2 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pr(px(if self.expanded {
                    (6.2 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pb(px(if self.expanded {
                    (3.8 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pl(px(if self.expanded {
                    (5.2 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .flex()
                .flex_col()
                .child(heading);

            if self.config.components.progress {
                let weak_island_scrub = cx.entity().downgrade();
                let rail_h = (1.9 * cqw) as f32;
                let thumb_w = (0.8 * cqw) as f32;
                let timeline_disabled = self.state.track.is_none() || duration <= 0.0;
                let thumb_ratio = (pct.clamp(0.0, 100.0) * 0.01) as f32;
                let scrub = div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("island-seek".into(), b.clone(), cx);
                        twilight_ui::audit::record("island-player-scrubber".into(), b, cx)
                    })
                    .relative()
                    .w_full()
                    .h(px(rail_h))
                    .when(timeline_disabled, |d| d.opacity(0.55))
                    .child(
                        ThemedScrubBar::new("island-scrub", pct, track_weak, track_fill)
                            .heights(rail_h, rail_h, rail_h)
                            .pointer_inset(thumb_w * 0.5)
                            .track_focus(&seek_focus)
                            .keyboard_value(if duration > 0.0 {
                                self.state.current_time / duration * 100.0
                            } else {
                                0.0
                            })
                            .keyboard(
                                l(locale, "播放进度", "Playback position"),
                                if duration > 0.0 { 10.0 / duration } else { 1.0 },
                            )
                            .disabled(timeline_disabled)
                            .on_scrub(move |next_pct, committed, _, app| {
                                let _ = weak_island_scrub.update(app, |this, cx| {
                                    let now_ms = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_millis() as u64)
                                        .unwrap_or(0);
                                    this.scrub_seek(next_pct, committed, now_ms);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(gpui::relative(thumb_ratio))
                            .ml(px(-thumb_w * thumb_ratio))
                            .w(px(thumb_w))
                            .h(px(rail_h))
                            .rounded_full()
                            .bg(text_strong)
                            .shadow(vec![BoxShadow {
                                color: hsla_from_rgb_u8(0, 0, 0, 0.35),
                                offset: point(px(0.0), px(1.0)),
                                blur_radius: px(5.0),
                                spread_radius: px(0.0),
                                inset: false,
                            }]),
                    );

                let mut bar_col = div()
                    .w_full()
                    .mt(px((2.4 * cqw) as f32))
                    .flex()
                    .flex_col()
                    .gap(px((0.7 * cqw) as f32))
                    .child(scrub);
                if self.config.components.time {
                    let time_sz = 11. * font_scale;
                    bar_col = bar_col.child(
                        div()
                            .px(px((0.25 * cqw) as f32))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(time_sz))
                            .line_height(px(time_sz))
                            .font_weight(FontWeight(700.))
                            .text_color(text_faint)
                            .child(format_time_mm_ss(pos_s))
                            .child(format_island_remaining_mm_ss(pos_s, duration)),
                    );
                }
                deck = deck.child(bar_col);
            }

            let button_bg = text_col.opacity(0.0);
            let button_hover_bg = text_col.opacity(0.13);
            let island_pill = |id: &'static str,
                               icon_bytes: &'static [u8],
                               icon_w: f32,
                               icon_h: f32,
                               fg: Hsla,
                               disabled: bool| {
                let mut el = div()
                    .on_children_prepainted(move |b, _, cx| {
                        let alias = match id {
                            "island-prev" => Some("island-player-skip-previous"),
                            "island-next" => Some("island-player-skip-next"),
                            _ => None,
                        };
                        if let Some(alias) = alias {
                            twilight_ui::audit::record(alias.to_owned(), b.clone(), cx);
                        }
                        twilight_ui::audit::record(id.to_owned(), b, cx)
                    })
                    .relative()
                    .id(id)
                    .role(gpui::Role::Button)
                    .aria_label(match id {
                        "island-prev" => l(locale, "上一首", "Previous track").to_owned(),
                        "island-next" => l(locale, "下一首", "Next track").to_owned(),
                        "island-fav" if self.state.favorite_liked => {
                            l(locale, "取消收藏", "Remove from favorites").to_owned()
                        }
                        "island-fav" => l(locale, "收藏", "Favorite").to_owned(),
                        "island-vol" => l(locale, "音量", "Volume").to_owned(),
                        _ => id.to_owned(),
                    })
                    .when(!disabled, |el| {
                        el.focusable()
                            .tab_stop(true)
                            .focus_visible(move |s| s.border_2().border_color(vis_col))
                    })
                    .size(px(action_sz))
                    .flex_none()
                    .rounded_full()
                    .bg(button_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .data(icon_bytes)
                            .w(px(icon_w))
                            .h(px(icon_h))
                            .flex_shrink_0()
                            .text_color(fg),
                    );
                if disabled {
                    el = el.opacity(0.58);
                } else {
                    el = el.cursor_pointer().hover(move |s| s.bg(button_hover_bg));
                }
                el
            };

            let mut actions = div()
                .relative()
                .w_full()
                .mt(px((1.6 * cqw) as f32))
                .h(px(action_sz))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .gap(px((6.8 * cqw) as f32));
            if self.config.components.favorite {
                let disabled = !self.state.favorite_available || self.state.favorite_loading;
                let color = if self.state.favorite_liked { accent_col } else { text_dim };
                let icon = (6.4 * cqw) as f32;
                let favorite = island_pill("island-fav", SVG_ISLAND_STAR, icon, icon, color, disabled)
                    .absolute().left_0().top_0()
                    .when(!disabled, |d| d.on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::ToggleFavorite);
                    })));
                actions = actions.child(favorite);
            }
            if self.config.components.skip && !self.volume_menu_open {
                actions = actions.child(
                    island_pill(
                        "island-prev",
                        SVG_ISLAND_RESTART,
                        (11.4 * cqw) as f32,
                        (10.2 * cqw) as f32,
                        text_strong,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::Previous);
                        cx.notify();
                    })),
                );
            }
            let play_svg = if self.state.is_playing {
                SVG_ISLAND_PAUSE
            } else {
                SVG_ISLAND_PLAY
            };
            let mut play_btn = div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("island-player-toggle".into(), b.clone(), cx);
                    twilight_ui::audit::record("island-play".into(), b, cx)
                })
                .relative()
                .id("island-play")
                .role(gpui::Role::Button)
                .aria_label(format!(
                    "{} {}",
                    if self.state.is_playing {
                        l(locale, "暂停", "Pause")
                    } else {
                        l(locale, "播放", "Play")
                    },
                    title
                ))
                .when(!play_disabled, |el| {
                    el.focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.border_2().border_color(vis_col))
                })
                .size(px(action_sz))
                .flex_none()
                .rounded_full()
                .bg(button_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .data(play_svg)
                        .w(px(play_w))
                        .h(px(play_h))
                        .flex_shrink_0()
                        .text_color(text_strong),
                );
            if play_disabled {
                play_btn = play_btn.opacity(0.58);
            } else {
                play_btn = play_btn
                    .cursor_pointer()
                    .hover(move |s| s.bg(button_hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::TogglePlay);
                        cx.notify();
                    }));
            }
            if !self.volume_menu_open {
                actions = actions.child(play_btn);
            }
            if self.config.components.skip && !self.volume_menu_open {
                actions = actions.child(
                    island_pill(
                        "island-next",
                        SVG_ISLAND_FORWARD,
                        (11.4 * cqw) as f32,
                        (10.2 * cqw) as f32,
                        text_strong,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::Next);
                        cx.notify();
                    })),
                );
            }

            if self.config.components.volume {
                let icon = (6.4 * cqw) as f32;
                let svg = if self.state.volume <= 0.001 {
                    SVG_ISLAND_VOLUME_MUTED
                } else {
                    SVG_ISLAND_VOLUME_ON
                };
                let color = if self.volume_menu_open { accent_col } else { text_dim };
                actions = actions.child(
                    island_pill("island-vol", svg, icon, icon, color, false)
                        .absolute().right_0().top_0()
                        .track_focus(&volume_button_focus)
                        .aria_expanded(self.volume_menu_open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.volume_menu_open = !this.volume_menu_open;
                            this.volume_dragging = false;
                            this.collapse_deadline = None;
                            cx.notify();
                        })),
                );
            }
            // Use the transport slot so that volume never obscures the lyrics or timeline.
            if self.volume_menu_open {
                let weak_island_vol = cx.entity().downgrade();
                let volume_focus = self.volume_focus.get_or_insert_with(|| cx.focus_handle()).clone();
                actions = actions.child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("island-volume-menu".into(), b, cx)
                        })
                        .id("island-volume-menu")
                        .w(px((56. * cqw) as f32))
                        .h(px(action_sz))
                        .px(px(10.))
                        .rounded_full()
                        .bg(text_col.opacity(0.08))
                        .flex()
                        .items_center()
                        .gap(px(7.7))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .on_children_prepainted(|b, _, cx| {
                                    twilight_ui::audit::record("island-mute".into(), b, cx)
                                })
                                .id("island-mute")
                                .role(gpui::Role::Button)
                                .aria_label(if self.state.volume <= 0.001 {
                                    l(locale, "取消静音", "Unmute")
                                } else {
                                    l(locale, "静音", "Mute")
                                })
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(move |s| s.border_2().border_color(accent_col))
                                .size(px(26.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(text_col.opacity(0.08))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(text_col.opacity(0.13)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let volume = if this.state.volume <= 0.001 {
                                        if this.volume_before_mute > 0.0 {
                                            this.volume_before_mute
                                        } else {
                                            0.72
                                        }
                                    } else {
                                        this.volume_before_mute = this.state.volume;
                                        0.0
                                    };
                                    this.state.volume = volume;
                                    this.emit_command(MiniPlayerCommand::SetVolume {
                                        value: volume,
                                    });
                                    cx.notify();
                                }))
                                .child(
                                    svg()
                                        .data(if self.state.volume <= 0.001 {
                                            SVG_ISLAND_VOLUME_MUTED
                                        } else {
                                            SVG_ISLAND_VOLUME_ON
                                        })
                                        .size(px(15.))
                                        .text_color(text_col),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .on_children_prepainted(|b, _, cx| {
                                    twilight_ui::audit::record("island-volume-slider".into(), b, cx)
                                })
                                .child(
                                    ThemedScrubBar::new(
                                        "island-vol-scrub",
                                        self.state.volume * 100.0,
                                        text_col.opacity(0.16),
                                        accent_col,
                                    )
                                    .heights(4.0, 4.0, 11.0)
                                    .thumb(text_col, 11.)
                                    .persistent_thumb()
                                    .track_focus(&volume_focus)
                                    .keyboard(l(locale, "播放器音量", "Player volume"), 1.0)
                                    .on_scrub(
                                        move |pct, committed, _, app| {
                                            let _ = weak_island_vol.update(app, |this, cx| {
                                                this.scrub_volume(pct, committed);
                                                cx.notify();
                                            });
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .w(px(40.))
                                .flex_none()
                                .text_right()
                                .font_family("Twilight Deck Mono")
                                .text_size(px(11. * font_scale))
                                .text_color(text_col.opacity(0.8))
                                .child(format!("{}%", (self.state.volume * 100.0).round() as i32)),
                        ),
                );
            }

            deck = deck.child(actions).child(
                gpui::canvas(
                    |b, _, _| b,
                    |b, _, _, cx| {
                        twilight_ui::audit::record("site-island-panel".into(), vec![b], cx);
                    },
                )
                .absolute()
                .inset_0(),
            );
            surface = surface.child(deck);
        }

        if loading_visible {
            let loader_sz = if self.expanded {
                (6.4 * cqw) as f32
            } else {
                18.0
            };
            surface = surface.child(
                div()
                    .id("island-loader")
                    .absolute()
                    .inset_0()
                    .rounded(px(card_r))
                    .bg(css_to_hsla(&self.config.appearance.background_color, 1.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(loader_sz))
                    .line_height(px(loader_sz * 1.2))
                    .font_weight(FontWeight(400.))
                    .text_color(text_col)
                    .child(l(locale, "正在载入", "Loading")),
            );
        }

        if let Some(target) = self.pending_focus {
            match target {
                IslandFocusTarget::Summary if pose.summary_alpha > 0.001 => {
                    self.pending_focus = None;
                    self.focus_guard = true;
                    window.focus(&summary_focus, cx);
                    let weak = cx.entity().downgrade();
                    window.on_next_frame(move |_window, cx| {
                        let _ = weak.update(cx, |this, _cx| {
                            this.focus_guard = false;
                        });
                    });
                }
                IslandFocusTarget::VolumeButton => {
                    self.pending_focus = None;
                    window.focus(&volume_button_focus, cx);
                }
                _ => {}
            }
        }

        div()
            .id("dynamic-island-root")
            .track_focus(&keyboard_focus)
            .tab_stop(false)
            // GPUI does not deliver the surface's `on_hover(false)` when the
            // pointer exits the transparent companion window entirely. The
            // full-window root does receive that leave, so use it to arm the
            // same blog-style 420ms auto-collapse timer.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.on_pointer_hover(false, Instant::now());
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                if stroke.key == "tab" {
                    if !this.expanded {
                        this.set_expanded(true, Instant::now());
                    }
                    this.collapse_deadline = None;
                    let backwards = stroke.modifiers.shift;
                    w.on_next_frame(move |w, cx| {
                        if backwards {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                } else if stroke.key == "escape" {
                    let mut handled = false;
                    if this.volume_menu_open {
                        this.volume_menu_open = false;
                        this.volume_dragging = false;
                        this.pending_focus = Some(IslandFocusTarget::VolumeButton);
                        handled = true;
                    } else if this.expanded {
                        this.set_expanded(false, Instant::now());
                        this.pending_focus = Some(IslandFocusTarget::Summary);
                        handled = true;
                    }
                    if handled {
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }))
            .relative()
            .size_full()
            .font(gpui::Font {
                family: "Inter".into(),
                fallbacks: Some(FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..Default::default()
            })
            .child(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::MiniPlayerTrackSnapshot;
    use std::sync::Mutex;

    fn island_with_commands() -> (DynamicIslandWindow, Arc<Mutex<Vec<MiniPlayerCommand>>>) {
        let commands = Arc::new(Mutex::new(Vec::new()));
        let sink = commands.clone();
        let island = DynamicIslandWindow::new(
            DynamicIslandConfig::default(),
            LogicalRect::new(0, 0, 1280, 800),
            DynamicIslandCallbacks {
                on_command: Some(Arc::new(move |c| sink.lock().unwrap().push(c))),
                ..Default::default()
            },
        );
        (island, commands)
    }

    fn island_track() -> MiniPlayerTrackSnapshot {
        MiniPlayerTrackSnapshot {
            id: "track-1".into(),
            title: "deep sea adventure".into(),
            artist: "artist".into(),
            ..Default::default()
        }
    }

    fn island_timed_lyric(time: Option<f64>, original: &str) -> DynamicIslandLyricLine {
        DynamicIslandLyricLine {
            time,
            original: original.into(),
            translation: None,
            romanization: None,
        }
    }

    #[test]
    fn island_pointer_values_win_until_release_without_duplicate_commands() {
        let commands = Arc::new(Mutex::new(Vec::new()));
        let sink = commands.clone();
        let mut island = DynamicIslandWindow::new(
            DynamicIslandConfig::default(),
            LogicalRect::new(0, 0, 1280, 800),
            DynamicIslandCallbacks {
                on_command: Some(Arc::new(move |c| sink.lock().unwrap().push(c))),
                ..Default::default()
            },
        );
        let snapshot = MiniPlayerStateSnapshot {
            current_time: 30.,
            duration: 180.,
            volume: 0.72,
            is_playing: true,
            ..Default::default()
        };
        island.set_state(snapshot.clone(), 1000);
        island.scrub_seek(25., false, 2000);
        island.scrub_seek(60., false, 2100);
        island.set_state(
            MiniPlayerStateSnapshot {
                current_time: 1.,
                volume: 0.9,
                ..snapshot.clone()
            },
            2200,
        );
        assert_eq!(island.state.current_time, 108.);
        assert_eq!(island.playback_position(4000), 108.);
        assert_eq!(commands.lock().unwrap().len(), 2);
        island.scrub_seek(60., true, 2300);
        assert_eq!(commands.lock().unwrap().len(), 2);
        island.set_state(
            MiniPlayerStateSnapshot {
                current_time: 62.,
                ..snapshot.clone()
            },
            2400,
        );
        assert_eq!(island.state.current_time, 62.);
        island.scrub_volume(38., false);
        island.set_state(
            MiniPlayerStateSnapshot {
                volume: 0.9,
                ..snapshot.clone()
            },
            2500,
        );
        assert_eq!(island.state.volume, 0.38);
        assert_eq!(island.volume_before_mute, 0.38);
        island.scrub_volume(38., true);
        assert_eq!(commands.lock().unwrap().len(), 3);
        island.set_state(snapshot, 2600);
        assert_eq!(island.state.volume, 0.72);
        // A native range keyboard change is committed immediately, including 0.1s rounding.
        island.scrub_seek(62.1 / 180. * 100., true, 2700);
        assert_eq!(island.state.current_time, 62.1);
        assert!(!island.seek_dragging);
    }

    #[test]
    fn island_remaining_time_always_uses_unicode_minus() {
        assert_eq!(format_island_remaining_mm_ss(0.0, 0.0), "\u{2212}0:00");
        assert_eq!(format_island_remaining_mm_ss(12.0, -5.0), "\u{2212}0:00");
        assert_eq!(format_island_remaining_mm_ss(45.0, 240.0), "\u{2212}3:15");
        assert_eq!(format_island_remaining_mm_ss(300.0, 240.0), "\u{2212}0:00");
    }

    #[test]
    fn dynamic_island_expanded_372x176_collapsed_212x40_and_morph_curve() {
        let display = LogicalRect::new(0, 0, 1920, 1080);
        let cfg = DynamicIslandConfig::default();
        let layout =
            resolve_dynamic_island_layout(&cfg, display.width - DYNAMIC_ISLAND_EDGE_MARGIN * 2);
        assert_eq!(layout.width, 372);
        assert_eq!(layout.height, 176);
        assert_eq!(layout.expanded_radius, 44);
        assert_eq!(layout.collapsed.width, 212);
        assert_eq!(layout.collapsed.height, 40);
        // Collapsed pill radius clamps to half collapsed_height (min(20, 40 / 2) = 20).
        assert_eq!(layout.collapsed.radius, 20);
        assert_eq!(layout.collapsed.x, (372 - 212) / 2);

        let bounds = resolve_dynamic_island_window_bounds(&cfg, &layout, display);
        assert_eq!(bounds.x, (1920 - 372) / 2);
        assert_eq!(bounds.y, 12);
        assert_eq!(bounds.width, 372);
        assert_eq!(bounds.height, 176);

        // Morph start and end bounds match collapsed pill and expanded deck.
        let (x0, w0, h0, r0) = interpolate_island_surface_rect(&layout, 0.0);
        assert_eq!(
            (
                x0.round() as i32,
                w0.round() as i32,
                h0.round() as i32,
                r0.round() as i32
            ),
            (80, 212, 40, 20)
        );
        let (x1, w1, h1, r1) = interpolate_island_surface_rect(&layout, 1.0);
        assert_eq!(
            (
                x1.round() as i32,
                w1.round() as i32,
                h1.round() as i32,
                r1.round() as i32
            ),
            (0, 372, 176, 44)
        );

        // 6-bar `raw^0.58` visualizer transformation check.
        let (lvl, op) = island_visualizer_bar(0.25);
        assert!((lvl - 0.25_f32.powf(0.58)).abs() < 1e-6);
        assert!((op - (0.24 + lvl * 0.76)).abs() < 1e-6);
    }

    #[test]
    fn dynamic_island_hover_420ms_collapse_ownership_and_shape_guard() {
        let display = LogicalRect::new(0, 0, 1920, 1080);
        let mut island = DynamicIslandWindow::new(
            DynamicIslandConfig::default(),
            display,
            DynamicIslandCallbacks::default(),
        );

        let t0 = Instant::now();
        island.on_pointer_hover(true, t0);
        assert!(island.expanded);
        assert!(island.shape_transition.should_use_square_corners());

        // Mid-morph 260ms is partial progress and keeps square-corner AA guard active.
        assert!(island.tick(t0 + Duration::from_millis(260), 0));
        assert!(island.morph_progress > 0.0 && island.morph_progress < 1.0);
        assert!(island.shape_transition.should_use_square_corners());

        // After 520ms morph settles, morph_progress reaches 1.0; verify wall-clock shape guard expires too.
        let t1 = t0 + Duration::from_millis(550);
        island.tick(t1, 0);
        assert!((island.morph_progress - 1.0).abs() < 1e-5);
        let mut quick_guard = DynamicIslandShapeTransition::default();
        assert!(quick_guard.set_expanded(true, 0.02));
        std::thread::sleep(Duration::from_millis(25));
        assert!(!quick_guard.should_use_square_corners());

        // Pointer leaves -> 420ms collapse delay.
        island.on_pointer_hover(false, t1);
        island.tick(t1 + Duration::from_millis(300), 0);
        assert!(island.expanded);
        island.tick(t1 + Duration::from_millis(430), 0);
        assert!(!island.expanded);
        assert!(!island.shape_transition.should_use_square_corners());

        // Plugin vs host exclusivity.
        assert!(island.ownership.acquire("plugin.island"));
        assert!(!island.ownership.acquire("plugin.other"));
        assert!(island.ownership.acquire(HOST_DYNAMIC_ISLAND_OWNER));
        assert!(island.ownership.release(HOST_DYNAMIC_ISLAND_OWNER));
    }

    #[test]
    fn island_restart_seeks_to_zero_and_plays_only_when_paused_with_track() {
        let (mut island, commands) = island_with_commands();
        let track = island_track();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track.clone()),
                current_time: 42.0,
                duration: 180.0,
                is_playing: false,
                ..Default::default()
            },
            1000,
        );
        island.scrub_seek(50.0, false, 1100);
        assert!(island.seek_dragging);
        commands.lock().unwrap().clear();

        island.restart_playback(1200);
        assert!(!island.seek_dragging);
        assert_eq!(island.state.current_time, 0.0);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![
                MiniPlayerCommand::Seek { value: 0.0 },
                MiniPlayerCommand::Play
            ]
        );
        assert_eq!(island.playback_position(5000), 0.0);

        commands.lock().unwrap().clear();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track),
                current_time: 42.0,
                duration: 180.0,
                is_playing: true,
                ..Default::default()
            },
            2000,
        );
        island.restart_playback(3000);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![MiniPlayerCommand::Seek { value: 0.0 }]
        );
        assert_eq!(island.playback_position(3125), 0.125);
        assert_eq!(island.playback_position(4000), 0.25);

        commands.lock().unwrap().clear();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: None,
                current_time: 10.0,
                duration: 180.0,
                is_playing: false,
                ..Default::default()
            },
            4000,
        );
        island.restart_playback(5000);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![MiniPlayerCommand::Seek { value: 0.0 }]
        );
    }

    #[test]
    fn island_forward_adds_ten_seconds_clamps_and_never_autoplays() {
        let (mut island, commands) = island_with_commands();
        let track = island_track();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track.clone()),
                current_time: 50.0,
                duration: 180.0,
                is_playing: true,
                ..Default::default()
            },
            1000,
        );
        island.scrub_seek(10.0, false, 1100);
        assert!(island.seek_dragging);
        commands.lock().unwrap().clear();

        // Pointer state is resolved first: +10s from the committed/estimated position.
        island.forward_playback(1000);
        assert!(!island.seek_dragging);
        assert_eq!(island.state.current_time, 28.0);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![MiniPlayerCommand::Seek { value: 28.0 }]
        );

        commands.lock().unwrap().clear();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track.clone()),
                current_time: 175.0,
                duration: 180.0,
                is_playing: false,
                ..Default::default()
            },
            2000,
        );
        island.forward_playback(2000);
        assert_eq!(island.state.current_time, 180.0);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![MiniPlayerCommand::Seek { value: 180.0 }]
        );

        commands.lock().unwrap().clear();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track.clone()),
                current_time: 180.0,
                duration: 180.0,
                is_playing: false,
                ..Default::default()
            },
            3000,
        );
        island.forward_playback(3000);
        assert_eq!(island.state.current_time, 180.0);
        assert!(commands.lock().unwrap().is_empty());

        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track),
                current_time: 5.0,
                duration: 0.0,
                is_playing: false,
                ..Default::default()
            },
            4000,
        );
        island.forward_playback(4000);
        assert_eq!(island.state.current_time, 15.0);
        assert_eq!(
            *commands.lock().unwrap(),
            vec![MiniPlayerCommand::Seek { value: 15.0 }]
        );

        // Forward never emits Play/Pause/TogglePlay alongside its Seek.
        assert!(commands
            .lock()
            .unwrap()
            .iter()
            .all(|cmd| matches!(cmd, MiniPlayerCommand::Seek { .. })));
    }

    #[test]
    fn island_lyrics_show_prelude_before_first_timestamp_and_select_unsorted_lines() {
        let (mut island, _commands) = island_with_commands();
        let track = island_track();
        island.set_state(
            MiniPlayerStateSnapshot {
                track: Some(track.clone()),
                ..Default::default()
            },
            0,
        );
        let mut translation = island_timed_lyric(Some(20.0), "B");
        translation.translation = Some("翻译 B".into());
        island.lyrics = DynamicIslandLyricsPayload {
            track_id: Some(track.id.clone()),
            lines: vec![
                translation,
                island_timed_lyric(None, "untimed"),
                island_timed_lyric(Some(5.0), "A"),
                island_timed_lyric(Some(f64::NAN), "nan"),
            ],
        };

        let prelude = island
            .active_lyric(0.0)
            .expect("matching track keeps prelude before first line");
        assert_eq!(prelude.original, ISLAND_LYRIC_PRELUDE);
        assert_eq!(
            island.active_lyric(4.999).unwrap().original,
            ISLAND_LYRIC_PRELUDE
        );
        assert_eq!(island.active_lyric(5.0).unwrap().original, "A");
        assert_eq!(island.active_lyric(19.999).unwrap().original, "A");
        let active = island.active_lyric(20.0).unwrap();
        assert_eq!(active.original, "B");
        assert_eq!(active.translation.as_deref(), Some("翻译 B"));
        assert_eq!(island.active_lyric(999.0).unwrap().original, "B");

        island.lyrics.lines.clear();
        assert_eq!(
            island.active_lyric(100.0).unwrap().original,
            ISLAND_LYRIC_PRELUDE
        );
        island.lyrics.lines = vec![island_timed_lyric(None, "only untimed")];
        assert_eq!(
            island.active_lyric(100.0).unwrap().original,
            ISLAND_LYRIC_PRELUDE
        );

        island.lyrics.track_id = Some("other-track".into());
        assert!(island.active_lyric(20.0).is_none());

        island.lyrics.track_id = Some(track.id.clone());
        island.state.track = None;
        assert!(island.active_lyric(20.0).is_none());
    }

    #[test]
    fn island_respects_click_trigger_and_hover_reentry() {
        let mut legacy_click_config = DynamicIslandConfig::default();
        legacy_click_config.behavior.expand_trigger = DynamicIslandExpandTrigger::Click;
        let mut click_island = DynamicIslandWindow::new(
            legacy_click_config,
            LogicalRect::new(0, 0, 1280, 800),
            DynamicIslandCallbacks::default(),
        );
        let t0 = Instant::now();
        click_island.on_pointer_hover(true, t0);
        assert!(!click_island.expanded);
        click_island.set_expanded(true, t0);
        click_island.on_pointer_hover(false, t0 + Duration::from_millis(10));
        click_island.tick(t0 + Duration::from_millis(600), 0);
        assert!(click_island.expanded);

        let mut hover_island = DynamicIslandWindow::new(
            DynamicIslandConfig::default(),
            LogicalRect::new(0, 0, 1280, 800),
            DynamicIslandCallbacks::default(),
        );
        hover_island.on_pointer_hover(true, t0);
        assert!(hover_island.expanded);
        hover_island.set_expanded(false, t0);
        hover_island.on_pointer_hover(true, t0);
        assert!(!hover_island.expanded, "a stationary cursor must not undo Escape");
        hover_island.on_pointer_hover(false, t0);
        hover_island.on_pointer_hover(true, t0);
        assert!(hover_island.expanded);
        hover_island.on_pointer_hover(false, t0 + Duration::from_millis(10));
        hover_island.tick(t0 + Duration::from_millis(300), 0);
        assert!(hover_island.expanded);
        hover_island.on_pointer_hover(true, t0 + Duration::from_millis(310));
        hover_island.tick(t0 + Duration::from_millis(600), 0);
        assert!(hover_island.expanded);
        hover_island.on_pointer_hover(false, t0 + Duration::from_millis(610));
        hover_island.tick(t0 + Duration::from_millis(1029), 0);
        assert!(hover_island.expanded);
        hover_island.tick(t0 + Duration::from_millis(1030), 0);
        assert!(!hover_island.expanded);

        hover_island.set_expanded(true, t0 + Duration::from_millis(1100));
        hover_island.volume_dragging = true;
        hover_island.set_expanded(false, t0 + Duration::from_millis(1200));
        assert!(!hover_island.volume_dragging);
    }

    #[test]
    fn island_tick_demands_frames_only_while_something_moves() {
        let mut island = DynamicIslandWindow::new(
            DynamicIslandConfig::default(),
            LogicalRect::new(0, 0, 1280, 800),
            DynamicIslandCallbacks::default(),
        );
        let t0 = Instant::now();
        island.set_expanded(true, t0);
        assert!(
            island.tick(t0 + Duration::from_millis(120), 0),
            "opening morph keeps animating"
        );
        assert!(
            !island.tick(t0 + Duration::from_millis(600), 0),
            "idle expanded island requests no further frames"
        );
        island.set_expanded(false, t0 + Duration::from_millis(610));
        assert!(
            island.tick(t0 + Duration::from_millis(620), 0),
            "closing morph keeps animating"
        );
        assert!(
            !island.tick(t0 + Duration::from_millis(1500), 0),
            "settled collapsed island requests no further frames"
        );
        island.state.is_playing = true;
        assert!(
            island.tick(t0 + Duration::from_millis(1600), 0),
            "playing progress keeps continuous frames alive"
        );
    }

    #[test]
    fn island_window_opts_out_of_gpui_inactive_power_frame_caps() {
        let options = DynamicIslandWindow::window_options(
            &DynamicIslandConfig::default(),
            LogicalRect::new(0, 0, 1920, 1080),
        );
        assert!(options.inactive_frame_interval.is_none());
        assert!(options.low_power_frame_interval.is_none());
        assert!(options.thermal_frame_interval.is_none());
    }
}
