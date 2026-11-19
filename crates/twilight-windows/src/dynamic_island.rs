//! Always-expanded Dynamic Island overlay window (`dynamic-island`) with Win32 `SetWindowRgn`
//! carving, 520ms square-AA transition guard, `cubic-bezier(0.22, 1, 0.36, 1)` pill morph,
//! 6-bar `raw^0.58` audio wave, 420ms auto-collapse, and Host / `ui:overlay` plugin ownership.

use crate::common::{
    FrameRefreshGate, LogicalRect, MiniPlayerCommand, MiniPlayerCommandCallback,
    MiniPlayerStateSnapshot, ThemedScrubBar, companion_popup_window_options, css_to_hsla,
    format_remaining_mm_ss, format_time_mm_ss, is_six_digit_hex, normalize_hex_color,
    schedule_gpui_refresh_tick,
};
use gpui::prelude::*;
use gpui::{
    BoxShadow, Context, FontWeight, Hsla, MouseButton, Window, WindowOptions, div,
    linear_color_stop, linear_gradient, point, px,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{CoverImg, CubicBezier, SmoothedValue, ThemeIcon, hsla_from_rgb_u8};
use twilight_win32::window_ops::DynamicIslandShapeTransition;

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
    let lerp = |a: f32, b: f32| a + (b - a) * eased;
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
    morph_from: f32,
    morph_to: f32,
    collapse_deadline: Option<Instant>,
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
    pub callbacks: DynamicIslandCallbacks,
}

impl DynamicIslandWindow {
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
            morph_from: 0.0,
            morph_to: 0.0,
            collapse_deadline: None,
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
        self.state = next.normalized();
        self.state_received_at_ms = now_ms;
        if self.state.volume > 0.01 {
            self.volume_before_mute = self.state.volume;
        }
        let pct = self.progress_percent(now_ms);
        self.progress_smoother
            .set_target(pct, self.state.is_playing);
    }

    pub fn set_visualizer_bars(&mut self, raw_bars: &[f32]) {
        for (dst, src) in self
            .bars
            .iter_mut()
            .zip(raw_bars.iter().copied().chain(std::iter::repeat(0.0)))
        {
            *dst = if src.is_finite() {
                src.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }

    pub fn set_expanded(&mut self, next: bool, now: Instant) {
        self.collapse_deadline = None;
        if self.expanded == next {
            return;
        }
        self.expanded = next;
        if !next {
            self.volume_menu_open = false;
        }
        let scale = self.config.behavior.motion.scale();
        self.shape_transition.set_expanded(next, scale);
        if scale <= 0.0 {
            self.morph_progress = if next { 1.0 } else { 0.0 };
            self.morph_started_at = None;
        } else {
            self.morph_from = self.morph_progress;
            self.morph_to = if next { 1.0 } else { 0.0 };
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
        } else if self.expanded && !self.volume_menu_open {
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
            if !self.volume_menu_open {
                self.set_expanded(false, now);
            }
        }

        let mut animating = self.collapse_deadline.is_some() || self.state.is_playing;

        if let Some(started) = self.morph_started_at {
            let total_ms = DYNAMIC_ISLAND_MORPH_DURATION_MS * self.config.behavior.motion.scale();
            if total_ms <= 1.0 {
                self.morph_progress = self.morph_to;
                self.morph_started_at = None;
            } else {
                let elapsed_ms = now.duration_since(started).as_secs_f64() * 1000.0;
                let frac = (elapsed_ms / total_ms).clamp(0.0, 1.0) as f32;
                self.morph_progress = self.morph_from + (self.morph_to - self.morph_from) * frac;
                if frac >= 1.0 {
                    self.morph_progress = self.morph_to;
                    self.morph_started_at = None;
                } else {
                    animating = true;
                }
            }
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
        let pos = self
            .state
            .estimate_playback_time(now_ms, self.state_received_at_ms);
        ((pos / self.state.duration) * 100.0).clamp(0.0, 100.0)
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
        top_color: Hsla,
        bottom_color: Hsla,
    ) -> gpui::Div {
        let gap = if width >= 40.0 { 3.5 } else { 2.5 };
        let mut row = div()
            .w(px(width))
            .h(px(height))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap));
        for &raw in &self.bars {
            let (level, opacity) = island_visualizer_bar(raw);
            let bar_h = (height * (0.12 + level * 0.88)).clamp(3.0, height);
            let top_alpha = if self.state.is_playing {
                opacity.clamp(0.45, 1.0)
            } else {
                0.35
            };
            let bot_alpha = (top_alpha * 0.58).clamp(0.20, 0.72);
            row = row.child(
                div()
                    .w(px(2.5))
                    .h(px(bar_h))
                    .rounded_full()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(top_color.opacity(top_alpha), 0.0),
                        linear_color_stop(bottom_color.opacity(bot_alpha), 1.0),
                    )),
            );
        }
        row
    }
}

impl Render for DynamicIslandWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "windows")]
        self.sync_native_win32(window);

        let now = Instant::now();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if self.tick(now, now_ms) {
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
        let (card_x, card_w, card_h, card_r) =
            interpolate_island_surface_rect(&layout, self.morph_progress);
        let cqw = f64::from(layout.width) / 100.0;
        let energy = if self.config.appearance.audio_reactive {
            island_visualizer_energy(&self.bars)
        } else {
            0.0
        };

        let bg_alpha = f32::from(self.config.appearance.background_opacity) / 100.0;
        let bg_start = css_to_hsla(&self.config.appearance.background_color, bg_alpha);
        let bg_end = css_to_hsla(&self.config.appearance.background_color, bg_alpha * 0.84);
        let text_col = css_to_hsla(&self.config.appearance.text_color, 1.0);
        let accent_hex = self
            .config
            .resolve_accent_hex(&self.state.dominant_color, self.state.track.is_some());
        let accent_col = css_to_hsla(&accent_hex, 1.0);
        let vis_col = css_to_hsla(&self.config.appearance.visualizer_color, 1.0);
        let font_scale = f32::from(self.config.appearance.font_scale) / 100.0;

        let pos_s = self
            .state
            .estimate_playback_time(now_ms, self.state_received_at_ms);
        let title = self
            .state
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "暂无播放".into());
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
                .and_then(|l| l.translation.as_deref().or(l.romanization.as_deref()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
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

        let glow_alpha = if self.state.is_playing {
            (0.11 + energy * 0.09).clamp(0.10, 0.22)
        } else {
            0.07
        };

        let mut surface = div()
            .id("dynamic-island-surface")
            .absolute()
            .left(px(card_x))
            .top(px(0.0))
            .w(px(card_w))
            .h(px(card_h))
            .rounded(px(card_r))
            .bg(linear_gradient(
                145.0,
                linear_color_stop(bg_start, 0.0),
                linear_color_stop(bg_end, 1.0),
            ))
            .border_1()
            .border_color(text_col.opacity(0.09))
            .shadow(vec![BoxShadow {
                color: text_col.opacity(0.07),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            }])
            .overflow_hidden()
            .text_color(text_col)
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .w(px(card_w * 0.65))
                    .h(px(card_h * 0.72))
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(accent_col.opacity(glow_alpha), 0.0),
                        linear_color_stop(Hsla::transparent_black(), 0.78),
                    )),
            )
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.on_pointer_hover(*hovered, Instant::now());
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.config.behavior.expand_trigger == DynamicIslandExpandTrigger::Click
                    || !this.expanded
                {
                    this.set_expanded(!this.expanded, Instant::now());
                    cx.notify();
                }
            }));

        if self.morph_progress < 0.35 {
            // Collapsed pill (250x48 default): 34x34 cover + title/lyric + 6-bar mini wave.
            let mini_art =
                f32::max(20.0, (layout.collapsed.height - 14) as f32) * (1.0 + energy * 0.035);
            let collapsed_primary = if self.config.components.collapsed_content
                == DynamicIslandCollapsedContent::Lyric
                && !lyric_text.is_empty()
            {
                lyric_text.to_string()
            } else {
                title.clone()
            };
            surface = surface.child(
                div()
                    .size_full()
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .when(self.config.components.cover, |d| {
                        d.child(CoverImg::new(
                            cover_src.clone(),
                            px(mini_art),
                            px(mini_art * 0.29),
                        ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(11.5 * font_scale))
                                    .font_weight(FontWeight::BOLD)
                                    .truncate()
                                    .child(collapsed_primary),
                            )
                            .when(
                                self.config.components.collapsed_content
                                    != DynamicIslandCollapsedContent::Artwork,
                                |d| {
                                    d.child(
                                        div()
                                            .text_size(px(9.5 * font_scale))
                                            .text_color(text_col.opacity(0.56))
                                            .truncate()
                                            .child(artist.clone()),
                                    )
                                },
                            ),
                    )
                    .when(self.config.components.visualizer, |d| {
                        d.child(self.render_wave_bars(38.0, 20.0, vis_col, accent_col))
                    }),
            );
        } else {
            // Expanded card in `cqw` proportions (`17.55cqw` cover, `7.2x8.2cqw` wave, `1.9cqw` rail, `12.8cqw` play).
            let exp_art = (17.55 * cqw) as f32;
            let wave_w = (7.2 * cqw) as f32;
            let wave_h = (8.2 * cqw) as f32;
            let play_sz = (12.8 * cqw) as f32;
            let pct = self.progress_smoother.value();
            let duration = self.state.duration.max(0.0);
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

            let primary_heading = if self.config.components.lyric && !lyric_text.is_empty() {
                lyric_text.to_string()
            } else {
                title.clone()
            };

            let heading = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px((2.8 * cqw) as f32))
                .when(self.config.components.cover, |d| {
                    d.child(CoverImg::new(cover_src, px(exp_art), px(exp_art * 0.24)))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(14.5 * font_scale))
                                .font_weight(FontWeight::BOLD)
                                .truncate()
                                .child(primary_heading),
                        )
                        .child(
                            div()
                                .text_size(px(11.5 * font_scale))
                                .text_color(text_col.opacity(0.65))
                                .truncate()
                                .child(secondary_line),
                        ),
                )
                .when(self.config.components.visualizer, |d| {
                    d.child(self.render_wave_bars(wave_w, wave_h, vis_col, accent_col))
                });

            let mut deck = div()
                .size_full()
                .px(px((5.2 * cqw) as f32))
                .py(px((4.2 * cqw) as f32))
                .flex()
                .flex_col()
                .justify_between()
                .child(heading);

            if self.config.components.progress {
                let weak_island_scrub = cx.entity().downgrade();
                let rail_h = (1.8 * cqw).clamp(5.0, 7.0) as f32;
                let mut bar_col = div().w_full().flex().flex_col().gap(px(4.0)).child(
                    ThemedScrubBar::new(
                        "island-scrub",
                        pct,
                        text_col.opacity(0.18),
                        hsla_from_rgb_u8(232, 232, 238, 0.96),
                    )
                    .heights(rail_h, (rail_h + 1.5).min(8.0), 16.0)
                    .disabled(self.state.track.is_none() || duration <= 0.0)
                    .on_scrub(move |next_pct, committed, _, app| {
                        let _ = weak_island_scrub.update(app, |this, cx| {
                            let secs = (next_pct / 100.0) * duration;
                            this.state.current_time = secs;
                            if committed {
                                this.emit_command(MiniPlayerCommand::Seek { value: secs });
                            }
                            cx.notify();
                        });
                    }),
                );
                if self.config.components.time {
                    bar_col = bar_col.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px((2.8 * cqw) as f32 * font_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_col.opacity(0.56))
                            .child(format_time_mm_ss(pos_s))
                            .child(format_remaining_mm_ss(pos_s, duration)),
                    );
                }
                deck = deck.child(bar_col);
            }

            let action_sz = ((10.0 * cqw) as f32).clamp(36.0, 44.0);
            let pill_bg = text_col.opacity(0.08);
            let pill_hover_bg = text_col.opacity(0.15);
            let island_pill = |id: &'static str, slot: ThemeIconSlot, fg: Hsla, active: bool| {
                div()
                    .id(id)
                    .size(px(action_sz))
                    .rounded_full()
                    .bg(if active {
                        accent_col.opacity(0.22)
                    } else {
                        pill_bg
                    })
                    .border_1()
                    .border_color(if active {
                        accent_col.opacity(0.36)
                    } else {
                        text_col.opacity(0.05)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pill_hover_bg))
                    .child(ThemeIcon::new(slot).size(px(17.0)).color(fg))
            };

            let mut actions = div()
                .w_full()
                .flex()
                .items_center()
                .justify_around()
                .gap(px(6.0));
            if self.config.components.favorite {
                let fav_fg = if self.state.favorite_liked {
                    accent_col
                } else {
                    text_col.opacity(0.72)
                };
                actions = actions.child(
                    island_pill("island-fav", fav_icon, fav_fg, self.state.favorite_liked)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.emit_command(MiniPlayerCommand::ToggleFavorite);
                            cx.notify();
                        })),
                );
            }
            if self.config.components.skip {
                actions = actions.child(
                    island_pill(
                        "island-prev",
                        ThemeIconSlot::PlaybackPrevious,
                        text_col,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.emit_command(MiniPlayerCommand::Previous);
                        cx.notify();
                    })),
                );
            }
            actions = actions.child(
                div()
                    .id("island-play")
                    .size(px(play_sz))
                    .rounded_full()
                    .bg(hsla_from_rgb_u8(74, 48, 56, 0.92))
                    .border_1()
                    .border_color(hsla_from_rgb_u8(255, 180, 200, 0.14))
                    .shadow(vec![BoxShadow {
                        color: hsla_from_rgb_u8(168, 92, 118, 0.24),
                        offset: point(px(0.0), px(4.0)),
                        blur_radius: px(16.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla_from_rgb_u8(94, 62, 72, 0.96)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.emit_command(MiniPlayerCommand::TogglePlay);
                        cx.notify();
                    }))
                    .child(
                        ThemeIcon::new(play_icon)
                            .size(px((play_sz * 0.44).clamp(18.0, 24.0)))
                            .color(text_col),
                    ),
            );
            if self.config.components.skip {
                actions = actions.child(
                    island_pill("island-next", ThemeIconSlot::PlaybackNext, text_col, false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.emit_command(MiniPlayerCommand::Next);
                            cx.notify();
                        })),
                );
            }
            if self.config.components.volume {
                actions = actions.child(
                    island_pill(
                        "island-vol",
                        ThemeIconSlot::NavigationZones,
                        text_col.opacity(0.76),
                        self.volume_menu_open,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = vol_icon;
                        this.volume_menu_open = !this.volume_menu_open;
                        cx.notify();
                    })),
                );
            }
            deck = deck.child(actions);

            if self.volume_menu_open {
                let weak_island_vol = cx.entity().downgrade();
                deck = deck.child(
                    div()
                        .absolute()
                        .right(px(14.0))
                        .bottom(px(50.0))
                        .w(px(184.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(hsla_from_rgb_u8(20, 20, 26, 0.94))
                        .border_1()
                        .border_color(text_col.opacity(0.14))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div().flex_1().child(
                                ThemedScrubBar::new(
                                    "island-vol-scrub",
                                    self.state.volume * 100.0,
                                    text_col.opacity(0.16),
                                    accent_col,
                                )
                                .heights(3.5, 5.0, 14.0)
                                .on_scrub(
                                    move |pct, committed, _, app| {
                                        let _ = weak_island_vol.update(app, |this, cx| {
                                            let v = (pct / 100.0).clamp(0.0, 1.0);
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
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(text_col.opacity(0.75))
                                .child(format!("{}%", (self.state.volume * 100.0).round() as i32)),
                        ),
                );
            }

            surface = surface.child(deck);
        }

        div().relative().size_full().child(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
