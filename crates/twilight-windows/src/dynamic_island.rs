//! Always-expanded Dynamic Island overlay window (`dynamic-island`) with Win32 `SetWindowRgn`
//! carving, 520ms square-AA transition guard, `cubic-bezier(0.22, 1, 0.36, 1)` pill morph,
//! 6-bar `raw^0.58` audio wave, 420ms auto-collapse, and Host / `ui:overlay` plugin ownership.

use crate::common::{
    FrameRefreshGate, LogicalRect, MiniPlayerCommand, MiniPlayerCommandCallback,
    MiniPlayerStateSnapshot, ThemedScrubBar, companion_popup_window_options, css_to_hsla,
    format_time_mm_ss, is_six_digit_hex, normalize_hex_color, schedule_gpui_refresh_tick,
};
use gpui::prelude::*;
use gpui::{
    BoxShadow, Context, FontFallbacks, FontWeight, Hsla, MouseButton, Window, WindowOptions, div,
    linear_color_stop, linear_gradient, point, px, svg,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_ui::{CoverImg, CubicBezier, SmoothedValue, hsla_from_rgb_u8};
use twilight_win32::window_ops::DynamicIslandShapeTransition;

#[path = "island_material.rs"]
mod material;
#[path = "island_motion.rs"]
mod motion;
#[path = "island_text.rs"]
mod tracked_text;

const SVG_ISLAND_STAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="m12 2.8 2.75 5.57 6.15.9-4.45 4.34 1.05 6.13L12 16.84l-5.5 2.9 1.05-6.13L3.1 9.27l6.15-.9L12 2.8Z"/></svg>"#;
const SVG_ISLAND_PREV: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M5 5h2v14H5Zm13 0L8 12l10 7V5Z"/></svg>"#;
const SVG_ISLAND_PLAY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="m8 5 11 7-11 7z"/></svg>"#;
const SVG_ISLAND_PAUSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M4 3h6v18H4zm10 0h6v18h-6z"/></svg>"#;
const SVG_ISLAND_NEXT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M17 5h2v14h-2ZM7 5l10 7-10 7V5Z"/></svg>"#;
const SVG_ISLAND_OUTPUT_ON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path d="m16 20-6.5 9h13L16 20Z" fill="currentColor"/><path d="M11.6 19.2a6 6 0 1 1 8.8 0M8.5 22.2a10 10 0 1 1 15 0M5.5 25.2a14 14 0 1 1 21 0" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"#;
const SVG_ISLAND_OUTPUT_MUTED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path d="m16 20-6.5 9h13L16 20Z" fill="currentColor"/><path d="M11.6 19.2a6 6 0 1 1 8.8 0M8.5 22.2a10 10 0 1 1 15 0M5.5 25.2a14 14 0 1 1 21 0M6 6l20 20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"#;
const SVG_ISLAND_VOLUME_ON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 9v6h4l5 4V5L8 9H4z" fill="currentColor"/><path d="M16 8.5a5 5 0 0 1 0 7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>"#;
const SVG_ISLAND_VOLUME_MUTED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 9v6h4l5 4V5L8 9H4z" fill="currentColor"/><path d="m17 9 4 4m0-4-4 4" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>"#;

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

const EXPANDED_FRAME_CQW: f64 = 6.2 + 17.55 + 2.2 + 12.8 + 4.2;
const EXPANDED_PROGRESS_CQW: f64 = 3.2 + 1.9;
const EXPANDED_TIME_GAP_CQW: f64 = 0.7;
const EXPANDED_TIME_TEXT_CQW: f64 = 3.0;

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
            text_color: "#ffffff".into(),
            accent_color: "#ff8fb6".into(),
            accent_source: DynamicIslandAccentSource::Custom,
            visualizer_color: "#a89de3".into(),
            font_scale: 100,
            collapsed_radius: 25,
            expanded_radius: 58,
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
            collapsed_width: 250,
            collapsed_height: 48,
            expanded_width: 430,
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

/// Computes exact expanded (`430×223` default) and collapsed (`250×48` default) layout geometry.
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
    keyboard_tools: bool,
    keyboard_focus: Option<gpui::FocusHandle>,
    seek_focus: Option<gpui::FocusHandle>,
    volume_focus: Option<gpui::FocusHandle>,
    seek_dragging: bool,
    volume_dragging: bool,
    pub volume_menu_open: bool,
    pub volume_before_mute: f64,
    pub bars: [f32; VISUALIZER_BAR_COUNT],
    pub progress_smoother: SmoothedValue,
    last_frame_instant: Instant,
    shape_transition: DynamicIslandShapeTransition,
    #[cfg(target_os = "windows")]
    last_applied_rgn: Option<(i32, i32, i32, i32, bool)>,
    #[cfg(target_os = "windows")]
    win32_styled: bool,
    refresh_gate: FrameRefreshGate,
    material: Option<material::Texture>,
    material_observed: bool,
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
            keyboard_tools: false,
            keyboard_focus: None,
            seek_focus: None,
            volume_focus: None,
            seek_dragging: false,
            volume_dragging: false,
            volume_menu_open: false,
            volume_before_mute: 0.72,
            bars: [0.0; VISUALIZER_BAR_COUNT],
            progress_smoother: SmoothedValue::for_progress(0.0),
            last_frame_instant: Instant::now(),
            shape_transition: DynamicIslandShapeTransition::default(),
            #[cfg(target_os = "windows")]
            last_applied_rgn: None,
            #[cfg(target_os = "windows")]
            win32_styled: false,
            refresh_gate: FrameRefreshGate::default(),
            material: None,
            material_observed: false,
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
        companion_popup_window_options(bounds, false, None, false, true, "dynamic-island")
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
        self.state = next;
        self.state_received_at_ms = now_ms;
        if self.state.volume > 0.0 {
            self.volume_before_mute = self.state.volume;
        }
        let pct = self.progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
    }

    pub fn set_visualizer_bars(&mut self, raw_bars: &[f32]) -> bool {
        let mut changed = false;
        for (dst, src) in self
            .bars
            .iter_mut()
            .zip(raw_bars.iter().copied().chain(std::iter::repeat(0.0)))
        {
            let next = if src.is_finite() {
                src.clamp(0.0, 1.0)
            } else {
                0.0
            };
            changed |= *dst != next;
            *dst = next;
        }
        changed
    }

    pub fn set_expanded(&mut self, next: bool, now: Instant) {
        self.collapse_deadline = None;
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
        if self.config.behavior.expand_trigger != DynamicIslandExpandTrigger::Hover {
            return;
        }
        if hovering {
            self.collapse_deadline = None;
            if !self.expanded {
                self.set_expanded(true, now);
            }
        } else if self.expanded && !self.volume_menu_open && !self.keyboard_tools {
            let delay = Duration::from_millis(u64::from(self.config.behavior.collapse_delay_ms));
            self.collapse_deadline = Some(now + delay);
        }
    }

    /// Advances morph `520ms` curve, `420ms` collapse delay, and progress smoother.
    pub fn tick(&mut self, now: Instant, now_ms: u64) -> bool {
        if let Some(deadline) = self.collapse_deadline
            && now >= deadline
        {
            self.collapse_deadline = None;
            if !self.volume_menu_open && !self.keyboard_tools {
                self.set_expanded(false, now);
            }
        }

        let mut animating = self.collapse_deadline.is_some() || self.state.is_playing;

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
        animating
    }

    pub fn active_lyric(&self, time_sec: f64) -> Option<&DynamicIslandLyricLine> {
        // An async lyric read belongs to the displayed track. A clock update
        // must never render the previous song's text while the next read runs.
        let track = self.state.track.as_ref()?;
        if self.lyrics.track_id.as_deref() != Some(track.id.as_str()) {
            return None;
        }
        let mut best: Option<&DynamicIslandLyricLine> = None;
        for line in &self.lyrics.lines {
            match line.time {
                Some(t) if t <= time_sec => best = Some(line),
                Some(_) => break,
                None => {}
            }
        }
        best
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

    fn emit_command(&self, cmd: MiniPlayerCommand) {
        if let Some(cb) = &self.callbacks.on_command {
            cb(cmd);
        }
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
        let px_x = (x_off as f32 * scale).round() as i32;
        let px_w = (w as f32 * scale).round().max(1.0) as i32;
        let px_h = (h as f32 * scale).round().max(1.0) as i32;
        let px_r = (r as f32 * scale).round().max(0.0) as i32;
        let key = (px_x, px_w, px_h, px_r, square);
        if self.last_applied_rgn != Some(key) {
            let _ = apply_dynamic_island_window_region(hwnd, px_x, px_w, px_h, px_r, square);
            self.last_applied_rgn = Some(key);
        }
    }

    fn render_wave_bars(
        &self,
        width: f32,
        height: f32,
        bar_width: f32,
        gap: f32,
        min_bar_h: f32,
        top_color: Hsla,
        bottom_color: Hsla,
    ) -> gpui::Div {
        let mut row = div()
            .w(px(width))
            .h(px(height))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap));
        for &raw in &self.bars {
            let (level, opacity) = island_visualizer_bar(raw);
            let bar_h = (height * (0.12 + level * 0.88)).clamp(min_bar_h, height);
            let bar_opacity = if self.state.is_playing {
                opacity.clamp(0.24, 1.0)
            } else {
                0.24
            };
            row = row.child(
                div()
                    .w(px(bar_width))
                    .h(px(bar_h))
                    .rounded_full()
                    .opacity(bar_opacity)
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(top_color, 0.0),
                        linear_color_stop(bottom_color, 1.0),
                    )),
            );
        }
        row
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
        let volume_focus = self
            .volume_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        if window.focused(cx).is_none() {
            window.focus(&keyboard_focus, cx);
        }
        #[cfg(target_os = "windows")]
        self.sync_native_win32(window);

        let now = Instant::now();
        #[cfg(feature = "visual-tests")]
        let now = self.capture_clock.unwrap_or(now);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let animating = self.tick(now, now_ms);
        #[cfg(feature = "visual-tests")]
        let animating = animating && self.capture_clock.is_none();
        if animating {
            schedule_gpui_refresh_tick(
                &self.refresh_gate,
                Duration::from_millis(16),
                cx,
                |this, _window, _cx| {
                    let ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    this.tick(Instant::now(), ms);
                },
                window,
            );
        }

        let layout = self.current_layout();
        let pose = self.motion.pose(now);
        let (card_x, card_w, card_h, card_r) = island_surface_at(&layout, pose.surface);
        // CSS container queries use the surface content box inside its 1px border.
        let cqw = f64::from((layout.width - 2).max(1)) / 100.0;
        let energy = if self.config.appearance.audio_reactive {
            island_visualizer_energy(&self.bars)
        } else {
            0.0
        };

        let bg_alpha = f32::from(self.config.appearance.background_opacity) / 100.0;
        let bg_start = css_to_hsla(&self.config.appearance.background_color, bg_alpha);
        let text_col = css_to_hsla(&self.config.appearance.text_color, 1.0);
        let accent_hex = self
            .config
            .resolve_accent_hex(&self.state.dominant_color, self.state.track.is_some());
        let accent_col = css_to_hsla(&accent_hex, 1.0);
        let vis_col = css_to_hsla(&self.config.appearance.visualizer_color, 1.0);
        let font_scale = f32::from(self.config.appearance.font_scale) / 100.0;

        let material_key = material::Key {
            width: layout.width as u32,
            height: layout.height as u32,
            surface_width: layout.width as u32,
            surface_height: layout.height as u32,
            offset_x: 0,
            accent: accent_col,
            visualizer: vis_col,
            background: bg_start,
            text: text_col,
            radius: layout.expanded_radius as f32,
            loading: self.state.is_loading,
        };
        if self.material.as_ref().is_none_or(|m| m.key != material_key) {
            if let Some(old) = self.material.take() {
                cx.drop_image(old.image, None);
                cx.drop_image(old.base, None);
            }
            self.material = Some(material::Texture::new(material_key));
        }
        if !self.material_observed {
            cx.on_release(|this, cx| {
                if let Some(old) = this.material.take() {
                    cx.drop_image(old.image, None);
                    cx.drop_image(old.base, None);
                }
            })
            .detach();
            self.material_observed = true;
        }
        let ambient = self.material.as_ref().unwrap().image.clone();
        let base = self.material.as_ref().unwrap().base.clone();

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
        let lyric_text = active_lyric.map(|l| l.original.trim()).unwrap_or_default();
        let secondary_line = if self.config.components.lyric && !lyric_text.is_empty() {
            active_lyric
                .and_then(|l| {
                    [l.translation.as_deref(), l.romanization.as_deref()]
                        .into_iter()
                        .flatten()
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                })
                .map(str::to_string)
                .unwrap_or_else(|| format!("{artist}/{title}"))
        } else {
            format!("{artist}/{title}")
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
                    .text_size(px(20.))
                    .line_height(px(20.))
                    .child("♪")
                    .into_any_element()
            }
        };

        let glow_factor = if self.state.is_playing {
            (0.68 + energy * 0.22).clamp(0.68, 0.90)
        } else {
            0.68
        };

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
            .border_1()
            .border_color(Hsla::transparent_black())
            .overflow_hidden()
            .text_color(text_col)
            .child(
                gpui::img(base)
                    .object_fit(gpui::ObjectFit::None)
                    .object_position(point(px(-card_x).into(), px(0.).into()))
                    .absolute()
                    .left(px(-1.))
                    .top(px(-1.))
                    .w(px(card_w))
                    .h(px(card_h))
                    .rounded(px(card_r)),
            )
            .child(
                gpui::img(ambient)
                    .object_fit(gpui::ObjectFit::None)
                    .object_position(point(px(-card_x).into(), px(0.).into()))
                    .absolute()
                    .left(px(-1.))
                    .top(px(-1.))
                    .w(px(card_w))
                    .h(px(card_h))
                    .rounded(px(card_r))
                    .opacity(glow_factor),
            )
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.on_pointer_hover(*hovered, Instant::now());
                cx.notify();
            }));

        if pose.summary_alpha > 0.001 {
            // Collapsed pill (250x48 default): 34x34 cover + title/lyric + 6-bar mini wave.
            let summary_scale = 1. - 0.02 * pose.summary_transform;
            let summary_w = (layout.collapsed.width - 2) as f32;
            let summary_h = (layout.collapsed.height - 2) as f32;
            let mini_art = f32::max(20.0, (layout.collapsed.height - 14) as f32)
                * (1.0 + energy * 0.035)
                * summary_scale;
            let collapsed_primary = if self.config.components.collapsed_content
                == DynamicIslandCollapsedContent::Lyric
                && !lyric_text.is_empty()
            {
                lyric_text.to_string()
            } else {
                title.clone()
            };
            let mini_wave_top = accent_col.blend(Hsla::white().opacity(0.40));
            surface = surface.child(
                div()
                    .id("island-summary")
                    .absolute()
                    .left(px(
                        layout.collapsed.x as f32 - card_x + summary_w * (1. - summary_scale) * 0.5
                    ))
                    .top(px(
                        -6. * pose.summary_transform + summary_h * (1. - summary_scale) * 0.5
                    ))
                    .opacity(pose.summary_alpha)
                    .role(gpui::Role::Button)
                    .aria_label(l(locale, "展开灵动岛", "Expand Dynamic Island"))
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_2().border_color(accent_col))
                    .when(!self.expanded, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.set_expanded(true, Instant::now());
                            cx.notify();
                        }))
                    })
                    .w(px(summary_w * summary_scale))
                    .h(px(summary_h * summary_scale))
                    .px(px(8.4 * summary_scale))
                    .flex()
                    .items_center()
                    .gap(px(8.68 * summary_scale))
                    .when(self.config.components.cover, |d| {
                        d.child(artwork(mini_art, mini_art * 0.29))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.12))
                            .when(
                                self.config.components.collapsed_content
                                    != DynamicIslandCollapsedContent::Artwork
                                    || !self.config.components.cover,
                                |d| {
                                    d.child(
                                        div()
                                            .text_size(px(9.8 * font_scale * summary_scale))
                                            .line_height(px(9.8
                                                * font_scale
                                                * summary_scale
                                                * 1.65))
                                            .font_weight(FontWeight(740.))
                                            .truncate()
                                            .child(collapsed_primary.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(8.12 * font_scale * summary_scale))
                                            .line_height(px(8.12
                                                * font_scale
                                                * summary_scale
                                                * 1.65))
                                            .font_weight(FontWeight(560.))
                                            .text_color(text_col.opacity(0.56))
                                            .truncate()
                                            .child(artist.clone()),
                                    )
                                },
                            ),
                    )
                    .when(self.config.components.visualizer, |d| {
                        d.child(self.render_wave_bars(
                            38.0,
                            20.0,
                            3.0,
                            2.0,
                            2.4,
                            mini_wave_top,
                            vis_col,
                        ))
                    })
                    .child(
                        gpui::canvas(
                            |b, _, _| b,
                            |b, _, _, cx| {
                                twilight_ui::audit::record("island-summary".into(), vec![b], cx);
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
            // Expanded card in `cqw` proportions (`17.55cqw` cover, `7.2x8.2cqw` wave, `1.9cqw` rail, `12.8cqw` play).
            let exp_art = (17.55 * cqw) as f32;
            let wave_w = (7.2 * cqw) as f32;
            let wave_h = (8.2 * cqw) as f32;
            let wave_bar_w = (0.72 * cqw) as f32;
            let wave_gap = (0.72 * cqw) as f32;
            let play_sz = (12.8 * cqw) as f32;
            let pct = self.progress_smoother.value();
            let duration = self.state.duration.max(0.0);
            let play_disabled = self.state.track.is_none() || self.state.is_loading;
            let fav_disabled = !self.state.favorite_available || self.state.favorite_loading;
            let exp_wave_top = vis_col.blend(Hsla::white().opacity(0.35));
            let exp_wave_bot = vis_col.blend(Hsla::black().opacity(0.55));

            let has_lyric = self.config.components.lyric && !lyric_text.is_empty();
            let heading = div()
                .w_full()
                .h(px((17.55 * cqw) as f32))
                .flex()
                .items_center()
                .gap(px((5.1 * cqw) as f32))
                .when(self.config.components.cover, |d| {
                    let scale = 0.86 + 0.14 * pose.artwork_transform;
                    d.child(
                        div()
                            .relative()
                            .size(px(exp_art))
                            .flex_none()
                            .opacity(pose.artwork_alpha)
                            .child(
                                div()
                                    .absolute()
                                    .left(px(-8. * (1. - pose.artwork_transform)
                                        + exp_art * (1. - scale) * 0.5))
                                    .top(px(8. * (1. - pose.artwork_transform)
                                        + exp_art * (1. - scale) * 0.5))
                                    .child(artwork(exp_art * scale, (3.65 * cqw) as f32 * scale)),
                            ),
                    )
                })
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("island-copy".into(), b, cx)
                        })
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px((0.35 * cqw) as f32))
                        .when(has_lyric, |d| d.relative().top(px((-1.0 * cqw) as f32)))
                        .when(has_lyric, |d| {
                            let size = (4.05 * cqw) as f32 * font_scale;
                            d.child(tracked_text::label(
                                "island-lyric",
                                lyric_text.to_owned(),
                                size,
                                size * 1.1,
                                FontWeight::EXTRA_BOLD,
                                -0.035,
                                text_col,
                            ))
                        })
                        .child(tracked_text::label(
                            "island-secondary",
                            secondary_line,
                            (if has_lyric { 3.55 } else { 3.8 } * cqw) as f32 * font_scale,
                            (if has_lyric { 3.55 } else { 3.8 } * cqw) as f32 * font_scale * 1.08,
                            FontWeight(if has_lyric { 560. } else { 680. }),
                            -0.03,
                            text_col.opacity(if has_lyric { 0.62 } else { 0.78 }),
                        )),
                )
                .when(self.config.components.visualizer, |d| {
                    d.child(div().relative().left(px((-0.8 * cqw) as f32)).child(
                        self.render_wave_bars(
                            wave_w,
                            wave_h,
                            wave_bar_w,
                            wave_gap,
                            (wave_h * 0.12).max(2.0),
                            exp_wave_top,
                            exp_wave_bot,
                        ),
                    ))
                });

            let mut deck = div()
                .absolute()
                .left(px(
                    -card_x + (layout.width - 2) as f32 * (1. - panel_scale) * 0.5
                ))
                .top(px(10. * (1. - pose.panel_transform)
                    + (layout.height - 2) as f32 * (1. - panel_scale) * 0.5))
                .w(px((layout.width - 2) as f32 * panel_scale))
                .h(px((layout.height - 2) as f32 * panel_scale))
                .opacity(pose.panel_alpha)
                .when(!self.expanded, |d| {
                    d.capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .capture_any_mouse_up(|_, _, cx| cx.stop_propagation())
                })
                .pt(px(if self.expanded {
                    (6.2 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pr(px(if self.expanded {
                    (6.7 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pb(px(if self.expanded {
                    (4.2 * cqw) as f32
                } else {
                    12. * panel_scale
                }))
                .pl(px(if self.expanded {
                    (5.7 * cqw) as f32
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
                        twilight_ui::audit::record("island-seek".into(), b, cx)
                    })
                    .relative()
                    .w_full()
                    .h(px(rail_h))
                    .when(timeline_disabled, |d| d.opacity(0.55))
                    .child(
                        ThemedScrubBar::new(
                            "island-scrub",
                            pct,
                            text_col.opacity(0.14),
                            text_col.opacity(0.87),
                        )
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
                            .bg(text_col)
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
                    .mt(px((3.2 * cqw) as f32))
                    .flex()
                    .flex_col()
                    .gap(px((0.7 * cqw) as f32))
                    .child(scrub);
                if self.config.components.time {
                    let time_sz = (3.0 * cqw) as f32 * font_scale;
                    bar_col = bar_col.child(
                        div()
                            .px(px((0.25 * cqw) as f32))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(time_sz))
                            .line_height(px(time_sz))
                            .font_weight(FontWeight::BOLD)
                            .text_color(text_col.opacity(0.50))
                            .child(format_time_mm_ss(pos_s))
                            .child(format_island_remaining_mm_ss(pos_s, duration)),
                    );
                }
                deck = deck.child(bar_col);
            }

            let action_sz = (10.4 * cqw) as f32;
            let slot_w = (14.8 * cqw) as f32;
            let action_gap = (1.25 * cqw) as f32;
            let pill_bg = text_col.opacity(0.045);
            let pill_hover_bg = text_col.opacity(0.13);
            let island_pill = |id: &'static str,
                               icon_bytes: &'static [u8],
                               icon_sz: f32,
                               fg: Hsla,
                               active_bg: bool,
                               disabled: bool,
                               x_offset: f32| {
                let mut el = div()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(id.to_owned(), b, cx)
                    })
                    .id(id)
                    .role(gpui::Role::Button)
                    .aria_label(match id {
                        "island-fav" => l(locale, "收藏", "Favorite"),
                        "island-prev" => l(locale, "上一首", "Previous track"),
                        "island-next" => l(locale, "下一首", "Next track"),
                        "island-vol" => l(locale, "音量", "Volume"),
                        _ => id,
                    })
                    .when(!disabled, |el| {
                        el.focusable()
                            .tab_stop(true)
                            .focus_visible(move |s| s.border_2().border_color(accent_col))
                    })
                    .size(px(action_sz))
                    .absolute()
                    .left(px((match id {
                        "island-fav" => 0.,
                        "island-prev" => 1.,
                        "island-next" => 3.,
                        "island-vol" => 4.,
                        _ => 0.,
                    }) * (slot_w + action_gap)
                        + (slot_w - action_sz) * 0.5))
                    .top(px((play_sz - action_sz) * 0.5))
                    .rounded_full()
                    .bg(if active_bg { pill_hover_bg } else { pill_bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .data(icon_bytes)
                            .size(px(icon_sz))
                            .flex_shrink_0()
                            .when(x_offset.abs() > 0.01, |s| s.ml(px(x_offset)))
                            .text_color(fg),
                    );
                if disabled {
                    el = el.opacity(0.58);
                } else {
                    el = el.cursor_pointer().hover(move |s| s.bg(pill_hover_bg));
                }
                el
            };

            let actions_w = (card_w.min((79.0 * cqw) as f32)).max(play_sz);
            let mut actions = div()
                .relative()
                .w(px(actions_w))
                .mx_auto()
                .mt(px((2.2 * cqw) as f32))
                .h(px(play_sz))
                .flex_none();
            if self.config.components.favorite {
                let fav_fg = if self.state.favorite_liked {
                    accent_col
                } else {
                    text_col.opacity(0.58)
                };
                let mut fav_btn = island_pill(
                    "island-fav",
                    SVG_ISLAND_STAR,
                    (5.8 * cqw) as f32,
                    fav_fg,
                    false,
                    fav_disabled,
                    0.0,
                );
                if !fav_disabled {
                    fav_btn = fav_btn.on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::ToggleFavorite);
                        cx.notify();
                    }));
                }
                actions = actions.child(fav_btn);
            }
            if self.config.components.skip {
                actions = actions.child(
                    island_pill(
                        "island-prev",
                        SVG_ISLAND_PREV,
                        (6.8 * cqw) as f32,
                        text_col,
                        false,
                        false,
                        (-0.15 * cqw) as f32,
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
                    twilight_ui::audit::record("island-play".into(), b, cx)
                })
                .id("island-play")
                .role(gpui::Role::Button)
                .aria_label(if self.state.is_playing {
                    l(locale, "暂停", "Pause")
                } else {
                    l(locale, "播放", "Play")
                })
                .when(!play_disabled, |el| {
                    el.focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.border_2().border_color(accent_col))
                })
                .size(px(play_sz))
                .absolute()
                .left(px(2. * (slot_w + action_gap) + (slot_w - play_sz) * 0.5))
                .top_0()
                .rounded_full()
                .bg(accent_col.opacity(0.18))
                .shadow(vec![
                    BoxShadow {
                        color: text_col.opacity(0.10),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(0.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: accent_col.opacity(0.14),
                        offset: point(px(0.0), px(5.0)),
                        blur_radius: px(14.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                ])
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .data(play_svg)
                        .w(px((7.2 * cqw) as f32))
                        .h(px((8.4 * cqw) as f32))
                        .flex_shrink_0()
                        .when(!self.state.is_playing, |s| s.ml(px((0.35 * cqw) as f32)))
                        .text_color(text_col),
                );
            if play_disabled {
                play_btn = play_btn.opacity(0.58);
            } else {
                play_btn = play_btn
                    .cursor_pointer()
                    .hover(move |s| s.bg(accent_col.opacity(0.30)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::TogglePlay);
                        cx.notify();
                    }));
            }
            actions = actions.child(play_btn);
            if self.config.components.skip {
                actions = actions.child(
                    island_pill(
                        "island-next",
                        SVG_ISLAND_NEXT,
                        (6.8 * cqw) as f32,
                        text_col,
                        false,
                        false,
                        (0.15 * cqw) as f32,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.emit_command(MiniPlayerCommand::Next);
                        cx.notify();
                    })),
                );
            }
            if self.config.components.volume {
                let vol_svg = if self.state.volume <= 0.001 {
                    SVG_ISLAND_OUTPUT_MUTED
                } else {
                    SVG_ISLAND_OUTPUT_ON
                };
                let vol_fg = if self.volume_menu_open {
                    text_col
                } else {
                    text_col.opacity(0.58)
                };
                actions = actions.child(
                    island_pill(
                        "island-vol",
                        vol_svg,
                        (5.9 * cqw) as f32,
                        vol_fg,
                        self.volume_menu_open,
                        false,
                        0.0,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.volume_menu_open = !this.volume_menu_open;
                        if !this.volume_menu_open {
                            this.volume_dragging = false;
                        }
                        cx.notify();
                    })),
                );
            }
            deck = deck.child(actions);

            if self.volume_menu_open {
                let weak_island_vol = cx.entity().downgrade();
                deck = deck.child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("island-volume-menu".into(), b, cx)
                        })
                        .id("island-volume-menu")
                        .absolute()
                        .right(px((0.5 * cqw) as f32
                            + ((layout.width - 2) as f32 - actions_w) * 0.5
                            + (slot_w - action_sz) * 0.5))
                        .bottom(px((4.2 * cqw) as f32 + (play_sz + action_sz) * 0.5 + 9.1))
                        .w(px(184.0))
                        .px(px(8.12))
                        .py(px(6.72))
                        .rounded_full()
                        .child(
                            twilight_ui::BackdropBlur::new("island-volume-blur", px(14.))
                                .rounded_filter(px(999.), 1.15),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded_full()
                                .bg(linear_gradient(
                                    145.,
                                    linear_color_stop(
                                        css_to_hsla(&self.config.appearance.background_color, 0.96),
                                        0.,
                                    ),
                                    linear_color_stop(
                                        css_to_hsla(&self.config.appearance.background_color, 1.)
                                            .blend(accent_col.opacity(0.18)),
                                        1.,
                                    ),
                                )),
                        )
                        .border_1()
                        .border_color(text_col.opacity(0.1))
                        .shadow(vec![BoxShadow {
                            color: hsla_from_rgb_u8(0, 0, 0, 0.44),
                            offset: point(px(0.), px(14.)),
                            blur_radius: px(34.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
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
                                .w(px(34.))
                                .flex_none()
                                .text_right()
                                .font_family("Twilight Deck Mono")
                                .text_size(px(7.7))
                                .text_color(text_col.opacity(0.62))
                                .child(format!("{}%", (self.state.volume * 100.0).round() as i32)),
                        ),
                );
            }

            surface = surface.child(deck);
        }

        div()
            .id("dynamic-island-root")
            .track_focus(&keyboard_focus)
            .tab_stop(false)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                if stroke.key == "tab" {
                    this.keyboard_tools = true;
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
                    if this.volume_menu_open {
                        this.volume_menu_open = false;
                        this.volume_dragging = false;
                    } else {
                        this.keyboard_tools = false;
                        this.set_expanded(false, Instant::now());
                        w.blur(cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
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

    #[test]
    fn island_pointer_values_win_until_release_without_duplicate_commands() {
        use std::sync::Mutex;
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
    fn dynamic_island_expanded_430x223_collapsed_250x48_and_morph_curve() {
        let display = LogicalRect::new(0, 0, 1920, 1080);
        let cfg = DynamicIslandConfig::default();
        let layout =
            resolve_dynamic_island_layout(&cfg, display.width - DYNAMIC_ISLAND_EDGE_MARGIN * 2);
        assert_eq!(layout.width, 430);
        assert_eq!(layout.height, 223);
        assert_eq!(layout.expanded_radius, 58);
        assert_eq!(layout.collapsed.width, 250);
        assert_eq!(layout.collapsed.height, 48);
        // Collapsed pill radius clamps to half collapsed_height (min(25, 48 / 2) = 24).
        assert_eq!(layout.collapsed.radius, 24);
        assert_eq!(layout.collapsed.x, (430 - 250) / 2);

        let bounds = resolve_dynamic_island_window_bounds(&cfg, &layout, display);
        assert_eq!(bounds.x, (1920 - 430) / 2);
        assert_eq!(bounds.y, 12);
        assert_eq!(bounds.width, 430);
        assert_eq!(bounds.height, 223);

        // Morph start and end bounds match collapsed pill and expanded deck.
        let (x0, w0, h0, r0) = interpolate_island_surface_rect(&layout, 0.0);
        assert_eq!(
            (
                x0.round() as i32,
                w0.round() as i32,
                h0.round() as i32,
                r0.round() as i32
            ),
            (90, 250, 48, 24)
        );
        let (x1, w1, h1, r1) = interpolate_island_surface_rect(&layout, 1.0);
        assert_eq!(
            (
                x1.round() as i32,
                w1.round() as i32,
                h1.round() as i32,
                r1.round() as i32
            ),
            (0, 430, 223, 58)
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
}
