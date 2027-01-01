//! Desktop Lyrics floating window (`desktop-lyrics`) + Windows Taskbar embedded lyrics band.
//!
//! Preserves geometry, 5 palettes, single/double slots, horizontal/vertical writing,
//! 110deg karaoke linear-wipe, 500ms hover toolbar, 6s hide-when-paused timer, locked
//! `WS_EX_TRANSPARENT` click-through with 120ms cursor polling over a `30x30px` unlock button,
//! 500ms taskbar topmost guard, and `rhine-experience-window` override styling.

use crate::common::{
    ExperienceWindowTheme, FrameRefreshGate, LogicalRect, companion_popup_window_options,
    css_to_hsla, mix_hex_colors, normalize_font_family_stack, normalize_hex_color,
    schedule_gpui_refresh_tick,
};
use crate::companion_drag::{self, DragScreen};
use gpui::prelude::*;
use gpui::{
    BoxShadow, Context, Div, FontWeight, Hsla, MouseButton, Render, SharedString, Window,
    WindowOptions, div, point, px,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_gpu_fx::lyric_fx;
use twilight_gpu_fx::{KaraokeMaskPlan, KaraokeWordTiming, build_karaoke_mask_plan};
use twilight_ui::{ActiveLocaleState, UiLocale, hsla_from_rgb_u8, l};
use twilight_win32::window_ops::{
    DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS, DesktopLyricsWindowConfig,
    constrain_desktop_lyrics_bounds, taskbar_lyrics_bounds,
};

use twilight_ui::lyric_text;

#[cfg(target_os = "windows")]
use crate::common::extract_win32_hwnd;
#[cfg(target_os = "windows")]
use twilight_win32::window_ops::{apply_desktop_lyrics_window_styles, enforce_taskbar_topmost,
    DesktopLyricsHoverTracker, TASKBAR_TOPMOST_GUARD_INTERVAL_MS};

/// Default floating horizontal desktop lyrics dimensions (`960x196`).
pub const DEFAULT_DESKTOP_LYRICS_WIDTH: i32 = 960;
pub const DEFAULT_DESKTOP_LYRICS_HEIGHT: i32 = 196;

/// Horizontal floating bounds clamps (`480..=1920 x 140..=320`).
pub const DESKTOP_LYRICS_MIN_WIDTH: i32 = 480;
pub const DESKTOP_LYRICS_MAX_WIDTH: i32 = 1920;
pub const DESKTOP_LYRICS_MIN_HEIGHT: i32 = 140;
pub const DESKTOP_LYRICS_MAX_HEIGHT: i32 = 320;

/// Vertical desktop lyrics defaults and clamps (`176x610`).
pub const DESKTOP_LYRICS_VERTICAL_DEFAULT_WIDTH: i32 = 176;
pub const DESKTOP_LYRICS_VERTICAL_DEFAULT_HEIGHT: i32 = 610;
pub const DESKTOP_LYRICS_VERTICAL_MIN_WIDTH: i32 = 160;
pub const DESKTOP_LYRICS_VERTICAL_MAX_WIDTH: i32 = 480;
pub const DESKTOP_LYRICS_VERTICAL_MIN_HEIGHT: i32 = 360;
pub const DESKTOP_LYRICS_VERTICAL_MAX_HEIGHT: i32 = 960;

/// Default distance above primary workArea bottom when position is unset (`56px`).
pub const DESKTOP_LYRICS_BOTTOM_MARGIN_PX: i32 = 56;
/// Hover delay before the toolbar reveals (`500ms`).
pub const DESKTOP_LYRICS_TOOLBAR_HOVER_DELAY_MS: u64 = 500;
/// Hover delay while locked before revealing the `30x30px` unlock button (`500ms`).
pub const DESKTOP_LYRICS_LOCKED_HOVER_DELAY_MS: u64 = 500;
/// Default hide-when-paused delay (`5s`).
pub const DEFAULT_PAUSE_HIDE_DELAY_SECS: u32 = 5;
/// Unlock pill square size inside the locked overlay (`30x30px`).
pub const DESKTOP_LYRICS_UNLOCK_BUTTON_SIZE_PX: i32 = 30;
/// Top padding before the unlock button center anchor (`7px` overlay top).
pub const DESKTOP_LYRICS_UNLOCK_BUTTON_TOP_PX: i32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsPlacement {
    #[default]
    Desktop,
    Taskbar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsDisplayMode {
    Single,
    #[default]
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsWritingMode {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsTextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsPalette {
    Accent,
    #[default]
    Sunset,
    Twilight,
    Warm,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Empty,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopLyricsTransportState {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DesktopLyricsTransportAction {
    Previous,
    PlayPause,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLyricsWord {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLyricsLine {
    pub id: String,
    #[serde(default)]
    pub start_ms: Option<i64>,
    #[serde(default)]
    pub end_ms: Option<i64>,
    pub text: String,
    #[serde(default)]
    pub translation: Option<String>,
    #[serde(default)]
    pub romanization: Option<String>,
    #[serde(default)]
    pub words: Vec<DesktopLyricsWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLyricsTrackSummary {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLyricsSession {
    pub session_id: String,
    pub content_revision: u64,
    pub track: Option<DesktopLyricsTrackSummary>,
    pub status: DesktopLyricsStatus,
    pub lyric_offset_ms: i64,
    #[serde(default)]
    pub lines: Vec<DesktopLyricsLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLyricsClockSnapshot {
    pub sequence: u64,
    pub epoch: u64,
    pub position_ms: f64,
    pub duration_ms: f64,
    pub rate: f64,
    pub state: DesktopLyricsTransportState,
    pub captured_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopLyricsSettingsV3 {
    pub placement: DesktopLyricsPlacement,
    pub taskbar_width: i32,
    pub taskbar_offset: i32,
    pub taskbar_font_size: f32,
    pub enabled: bool,
    pub window_width: i32,
    pub window_height: i32,
    pub window_x: i32,
    pub window_y: i32,
    /// The monitor `window_x`/`window_y` were measured on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_display: Option<String>,
    pub always_on_top: bool,
    pub locked: bool,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub line_gap: f32,
    pub palette: DesktopLyricsPalette,
    pub custom_active_color: String,
    pub custom_inactive_color: String,
    pub inactive_opacity: u8,
    pub translation_visible: bool,
    pub romanization_visible: bool,
    pub display_mode: DesktopLyricsDisplayMode,
    pub writing_mode: DesktopLyricsWritingMode,
    pub text_align: DesktopLyricsTextAlign,
    pub text_outline: bool,
    pub background_opacity: u8,
    pub shadow_strength: u8,
    pub motion_intensity: u8,
    pub hide_when_paused: bool,
    pub pause_hide_delay_seconds: u32,
    #[serde(default)]
    pub resolved_font_family: Option<String>,
    #[serde(default)]
    pub accent_color: Option<String>,
}

impl Default for DesktopLyricsSettingsV3 {
    fn default() -> Self {
        Self {
            placement: DesktopLyricsPlacement::Desktop,
            taskbar_width: 320,
            taskbar_offset: 8,
            taskbar_font_size: 18.0,
            enabled: false,
            window_width: DEFAULT_DESKTOP_LYRICS_WIDTH,
            window_height: DEFAULT_DESKTOP_LYRICS_HEIGHT,
            window_x: -1,
            window_y: -1,
            window_display: None,
            always_on_top: true,
            locked: false,
            font_family: "MiSans".to_string(),
            font_size: 36.0,
            font_weight: 400,
            line_gap: 12.0,
            palette: DesktopLyricsPalette::Sunset,
            custom_active_color: "#f3a6a6".to_string(),
            custom_inactive_color: "#f4e4df".to_string(),
            inactive_opacity: 48,
            translation_visible: false,
            romanization_visible: false,
            display_mode: DesktopLyricsDisplayMode::Double,
            writing_mode: DesktopLyricsWritingMode::Horizontal,
            text_align: DesktopLyricsTextAlign::Center,
            text_outline: true,
            background_opacity: 0,
            shadow_strength: 55,
            motion_intensity: 70,
            hide_when_paused: false,
            pause_hide_delay_seconds: DEFAULT_PAUSE_HIDE_DELAY_SECS,
            resolved_font_family: None,
            accent_color: Some("#7aa2ff".to_string()),
        }
    }
}

impl DesktopLyricsSettingsV3 {
    /// Clamps every setting to exact documented ranges.
    pub fn normalized(mut self) -> Self {
        self.taskbar_width = self.taskbar_width.clamp(160, 800);
        self.taskbar_offset = self.taskbar_offset.clamp(0, 100);
        self.taskbar_font_size = self.taskbar_font_size.clamp(12.0, 28.0);
        match self.writing_mode {
            DesktopLyricsWritingMode::Horizontal => {
                self.window_width = self
                    .window_width
                    .clamp(DESKTOP_LYRICS_MIN_WIDTH, DESKTOP_LYRICS_MAX_WIDTH);
                self.window_height = self
                    .window_height
                    .clamp(DESKTOP_LYRICS_MIN_HEIGHT, DESKTOP_LYRICS_MAX_HEIGHT);
            }
            DesktopLyricsWritingMode::Vertical => {
                if self.window_width >= 480 && self.window_height <= 320 {
                    self.window_width = DESKTOP_LYRICS_VERTICAL_DEFAULT_WIDTH;
                    self.window_height = DESKTOP_LYRICS_VERTICAL_DEFAULT_HEIGHT;
                } else {
                    self.window_width = self.window_width.clamp(
                        DESKTOP_LYRICS_VERTICAL_MIN_WIDTH,
                        DESKTOP_LYRICS_VERTICAL_MAX_WIDTH,
                    );
                    self.window_height = self.window_height.clamp(
                        DESKTOP_LYRICS_VERTICAL_MIN_HEIGHT,
                        DESKTOP_LYRICS_VERTICAL_MAX_HEIGHT,
                    );
                }
            }
        }
        self.font_size = self.font_size.clamp(20.0, 64.0);
        self.font_weight = self.font_weight.clamp(400, 800);
        self.line_gap = self.line_gap.clamp(0.0, 24.0);
        self.custom_active_color = normalize_hex_color(&self.custom_active_color, "#f3a6a6");
        self.custom_inactive_color = normalize_hex_color(&self.custom_inactive_color, "#f4e4df");
        self.inactive_opacity = self.inactive_opacity.clamp(20, 80);
        self.background_opacity = self.background_opacity.clamp(0, 60);
        self.shadow_strength = self.shadow_strength.clamp(0, 100);
        self.motion_intensity = self.motion_intensity.clamp(0, 100);
        self.pause_hide_delay_seconds = self.pause_hide_delay_seconds.clamp(2, 30);
        if self.font_family.trim().is_empty() {
            self.font_family = "MiSans".to_string();
        }
        self
    }

    /// Resolves effective settings when taskbar placement forces horizontal single-row locked mode.
    pub fn effective_for_bounds(
        &self,
        display_bounds: LogicalRect,
        work_area: LogicalRect,
    ) -> Self {
        let mut s = self.clone().normalized();
        if s.placement == DesktopLyricsPlacement::Taskbar {
            let tb = LogicalRect::from_win32_rect(taskbar_lyrics_bounds(
                display_bounds.to_win32_rect(),
                work_area.to_win32_rect(),
                s.taskbar_width,
                s.taskbar_offset,
            ));
            s.window_x = tb.x;
            s.window_y = tb.y;
            s.window_width = tb.width;
            s.window_height = tb.height;
            let divisor = if s.translation_visible { 1.8 } else { 1.08 };
            let fit = (f32::from(tb.height as i16).max(28.0) - 6.0) / divisor;
            s.font_size = s.taskbar_font_size.min(fit);
            s.writing_mode = DesktopLyricsWritingMode::Horizontal;
            s.display_mode = DesktopLyricsDisplayMode::Single;
            s.romanization_visible = false;
            s.always_on_top = true;
            s.locked = true;
        } else {
            let visible = s.resolve_bounds(display_bounds, work_area);
            s.window_x = visible.x;
            s.window_y = visible.y;
            s.window_width = visible.width;
            s.window_height = visible.height;
        }
        s
    }

    /// Taskbar lyrics and a window that was never moved belong to the primary monitor.
    pub fn display(&self, cx: &gpui::App) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
        if self.placement == DesktopLyricsPlacement::Taskbar
            || (self.window_x, self.window_y) == (-1, -1)
        {
            return cx.primary_display();
        }
        let saved = LogicalRect::new(
            self.window_x,
            self.window_y,
            self.window_width,
            self.window_height,
        );
        companion_drag::saved_display(self.window_display.as_deref(), saved, cx)
            .or_else(|| cx.primary_display())
    }

    /// Resolves exact window bounds on desktop (`56px` above workArea bottom when unset) or taskbar.
    pub fn resolve_bounds(
        &self,
        display_bounds: LogicalRect,
        work_area: LogicalRect,
    ) -> LogicalRect {
        let normalized = self.clone().normalized();
        if normalized.placement == DesktopLyricsPlacement::Taskbar {
            return LogicalRect::from_win32_rect(taskbar_lyrics_bounds(
                display_bounds.to_win32_rect(),
                work_area.to_win32_rect(),
                normalized.taskbar_width,
                normalized.taskbar_offset,
            ));
        }

        let requested = if normalized.window_x == -1 && normalized.window_y == -1 {
            LogicalRect::new(
                work_area.x + (work_area.width - normalized.window_width) / 2,
                work_area.y + work_area.height
                    - normalized.window_height
                    - DESKTOP_LYRICS_BOTTOM_MARGIN_PX,
                normalized.window_width,
                normalized.window_height,
            )
        } else {
            LogicalRect::new(
                normalized.window_x,
                normalized.window_y,
                normalized.window_width,
                normalized.window_height,
            )
        };
        LogicalRect::from_win32_rect(constrain_desktop_lyrics_bounds(
            requested.to_win32_rect(),
            work_area.to_win32_rect(),
        ))
    }

    /// Resolves active + inactive colors across the 5 built-in palettes (`accent`, `sunset`, `twilight`, `warm`, `custom`).
    pub fn palette_colors(&self) -> (String, String) {
        match self.palette {
            DesktopLyricsPalette::Accent => (
                normalize_hex_color(self.accent_color.as_deref().unwrap_or("#7aa2ff"), "#7aa2ff"),
                "#ffffff".to_string(),
            ),
            DesktopLyricsPalette::Sunset => ("#f3a6a6".to_string(), "#f4e4df".to_string()),
            DesktopLyricsPalette::Twilight => ("#9b8cff".to_string(), "#ddd7ff".to_string()),
            DesktopLyricsPalette::Warm => ("#fff1d6".to_string(), "#fff7e8".to_string()),
            DesktopLyricsPalette::Custom => (
                normalize_hex_color(&self.custom_active_color, "#f3a6a6"),
                normalize_hex_color(&self.custom_inactive_color, "#f4e4df"),
            ),
        }
    }
}

/// Active/next slot assignment matching `resolveDesktopLyricsSlots` in `shared/desktopLyrics.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLyricsSlot<'a> {
    pub slot: u8,
    pub line: Option<&'a DesktopLyricsLine>,
    pub active: bool,
    pub align_right: bool,
}

/// Binary searches the active lyric index for `position_ms` (`findDesktopLyricsActiveIndex`).
pub fn find_active_lyric_index(lines: &[DesktopLyricsLine], position_ms: f64) -> isize {
    let mut low: isize = 0;
    let mut high: isize = lines.len() as isize - 1;
    let mut answer: isize = -1;
    while low <= high {
        let middle = ((low + high) >> 1) as usize;
        match lines[middle].start_ms {
            None => low = middle as isize + 1,
            Some(start) if (start as f64) <= position_ms => {
                answer = middle as isize;
                low = middle as isize + 1;
            }
            Some(_) => high = middle as isize - 1,
        }
    }
    answer
}

/// Alternates lyric lines across slot 0 (left) and slot 1 (right) for double-line desktop lyrics.
pub fn resolve_desktop_lyrics_slots(
    lines: &[DesktopLyricsLine],
    active_index: isize,
) -> [ResolvedLyricsSlot<'_>; 2] {
    let display_idx = if active_index >= 0 {
        active_index as usize
    } else if !lines.is_empty() {
        0
    } else {
        return [
            ResolvedLyricsSlot {
                slot: 0,
                line: None,
                active: false,
                align_right: false,
            },
            ResolvedLyricsSlot {
                slot: 1,
                line: None,
                active: false,
                align_right: true,
            },
        ];
    };

    let active_slot = display_idx % 2;
    let next_slot = 1 - active_slot;
    let mut slots = [
        ResolvedLyricsSlot {
            slot: 0,
            line: None,
            active: false,
            align_right: false,
        },
        ResolvedLyricsSlot {
            slot: 1,
            line: None,
            active: false,
            align_right: true,
        },
    ];
    slots[active_slot] = ResolvedLyricsSlot {
        slot: active_slot as u8,
        line: lines.get(display_idx),
        active: active_index >= 0,
        align_right: active_slot == 1,
    };
    slots[next_slot] = ResolvedLyricsSlot {
        slot: next_slot as u8,
        line: lines.get(display_idx + 1),
        active: false,
        align_right: next_slot == 1,
    };
    slots
}

/// Computes normalized `[0.0, 1.0]` karaoke progress for a single word (`desktopLyricsWordProgress`).
pub fn word_karaoke_progress(word: &DesktopLyricsWord, position_ms: f64) -> f64 {
    let duration = (word.end_ms - word.start_ms).max(1) as f64;
    ((position_ms - word.start_ms as f64) / duration).clamp(0.0, 1.0)
}

/// Shrink to 72% before following the playback clock.
pub fn desktop_lyrics_fit_scale(content_extent: f32, available_extent: f32) -> f32 {
    if !content_extent.is_finite() || content_extent <= 0.0 || available_extent <= 0.0 {
        return 1.0;
    }
    (available_extent / content_extent).clamp(0.72, 1.0)
}

fn line_scroll_progress(
    line: &DesktopLyricsLine,
    next_start: Option<i64>,
    duration_ms: f64,
    pos_ms: f64,
) -> f32 {
    let Some(start) = line.start_ms else { return 0. };
    let next = next_start.filter(|&t| t > start);
    let end = line.end_ms.filter(|&t| t > start).or(next)
        .or_else(|| line.words.last().map(|w| w.end_ms).filter(|&t| t > start))
        .map_or(duration_ms, |t| t as f64);
    let end = next.map_or(end, |t| end.min(t as f64));
    let span = end - start as f64;
    if span <= 0. {
        return 0.;
    }
    // Give the first and last characters a short, stationary reading interval.
    let hold = (span * 0.1).min(600.);
    ((pos_ms - start as f64 - hold) / (span - 2. * hold)).clamp(0., 1.) as f32
}

fn horizontal_scroll(width: f32, available: f32, progress: f32, highlight: Option<f32>) -> f32 {
    let overflow = (width - available).max(0.);
    highlight.map_or(overflow * progress, |x| (x - available * 0.5).clamp(0., overflow))
}

fn horizontal_row(row: Div, width: f32, height: f32, available: f32, scroll: f32) -> Div {
    if width <= available + 1. {
        return row;
    }
    // GPUI clips both axes. Reserve vertical ink bleed without changing row spacing.
    let bleed = height.max(16.);
    div()
        .relative()
        .flex_shrink_0()
        .w(px(available))
        .h(px(height + 2. * bleed))
        .my(px(-bleed))
        .overflow_hidden()
        .child(row.absolute().top(px(bleed)).left(px(-scroll)).w(px(width)))
}

/// Builds a `twilight-gpu-fx` `KaraokeMaskPlan` from `DesktopLyricsLine` words for DX11 rendering.
pub fn build_line_karaoke_plan(
    line: &DesktopLyricsLine,
    word_index: usize,
    font_size_px: f64,
) -> Option<KaraokeMaskPlan> {
    let line_start_ms = line.start_ms?;
    let line_end_ms = line.end_ms.unwrap_or_else(|| {
        line.words
            .last()
            .map(|w| w.end_ms.max(line_start_ms + 4000))
            .unwrap_or(line_start_ms + 4000)
    });
    let safe_font = font_size_px.max(12.0);
    let timings: Vec<KaraokeWordTiming> = line
        .words
        .iter()
        .map(|w| {
            let char_count = w.text.chars().count().max(1) as f64;
            KaraokeWordTiming {
                time_sec: (w.start_ms as f64) / 1000.0,
                end_time_sec: (w.end_ms.max(w.start_ms + 1) as f64) / 1000.0,
                width_px: char_count * safe_font * 0.65,
                height_px: safe_font * 1.2,
                padding_px: 0.0,
            }
        })
        .collect();
    if timings.is_empty() {
        return None;
    }
    build_karaoke_mask_plan(
        &timings,
        word_index,
        (line_start_ms as f64) / 1000.0,
        (line_end_ms.max(line_start_ms + 1) as f64) / 1000.0,
        twilight_gpu_fx::LyricDirection::Ltr,
        lyric_fx::DEFAULT_WORD_FADE_WIDTH,
    )
}

/// The horizontal board reserves its top 38px for controls, outside the lyric text.
pub fn unlock_button_rect_in(window_width: i32, window_height: i32) -> LogicalRect {
    unlock_target(window_width, window_height, DesktopLyricsWritingMode::Horizontal)
}

fn unlock_target(width: i32, height: i32, writing: DesktopLyricsWritingMode) -> LogicalRect {
    let side = DESKTOP_LYRICS_UNLOCK_BUTTON_SIZE_PX.min(width).min(height).max(0);
    let x = (width - side).max(0);
    let y = (height - side).max(0);
    let inset = DESKTOP_LYRICS_UNLOCK_BUTTON_TOP_PX;
    let (left, top) = match writing {
        DesktopLyricsWritingMode::Horizontal => (x / 2, inset.min(y)),
        DesktopLyricsWritingMode::Vertical => (inset.min(x), y / 2),
    };
    LogicalRect::new(left, top, side, side)
}

/// Computes the `30x30px` unlock button hit rectangle in local window coordinates for default height.
pub fn unlock_button_rect(window_width: i32) -> LogicalRect {
    unlock_button_rect_in(window_width, DEFAULT_DESKTOP_LYRICS_HEIGHT)
}

/// Callbacks connecting [`DesktopLyricsWindow`] to the host settings / audio controller.
#[derive(Clone, Default)]
pub struct DesktopLyricsCallbacks {
    pub on_transport: Option<Arc<dyn Fn(DesktopLyricsTransportAction) + Send + Sync>>,
    pub persist: Option<
        Arc<
            dyn Fn(&DesktopLyricsSettingsV3, &DesktopLyricsSettingsV3) -> DesktopLyricsReceipt
                + Send
                + Sync,
        >,
    >,
    pub on_settings_patch: Option<Arc<dyn Fn(DesktopLyricsSettingsV3) + Send + Sync>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_bounds_committed: Option<Arc<dyn Fn(LogicalRect) + Send + Sync>>,
}

pub struct DesktopLyricsReceipt {
    pub current: DesktopLyricsSettingsV3,
    pub error: Option<String>,
}

/// Native color chooser used by desktop-lyric settings. Run on a background task.
#[cfg(windows)]
pub fn choose_lyric_color(initial: &str) -> Result<Option<String>, String> {
    choose_lyric_color_for_locale(initial, twilight_win32::locale::active_locale())
}

#[cfg(not(windows))]
pub fn choose_lyric_color(initial: &str) -> Result<Option<String>, String> {
    let initial = initial.trim_start_matches('#');
    if initial.len() != 6 || !initial.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid initial color".into());
    }
    #[cfg(target_os = "macos")]
    let output = std::process::Command::new("osascript")
        .args(["-e", "choose color"])
        .output()
        .map_err(|e| format!("open macOS color picker: {e}"))?;
    #[cfg(not(target_os = "macos"))]
    let output = std::process::Command::new("zenity")
        .args(["--color-selection", &format!("--color=#{initial}")])
        .output()
        .map_err(|e| format!("open system color picker: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if value.starts_with('#') && value.len() >= 7 {
        return Ok(Some(value[..7].to_ascii_lowercase()));
    }
    if let Some(rgb) = value.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let values = rgb.split(',').filter_map(|v| v.trim().parse::<u8>().ok()).collect::<Vec<_>>();
        if values.len() == 3 {
            return Ok(Some(format!("#{:02x}{:02x}{:02x}", values[0], values[1], values[2])));
        }
    }
    Err("system color picker returned an unsupported color".into())
}

#[cfg(not(windows))]
pub fn choose_lyric_color_for_locale(
    initial: &str,
    _locale: twilight_win32::Win32Locale,
) -> Result<Option<String>, String> {
    choose_lyric_color(initial)
}

/// Locale-aware native color chooser used by desktop-lyric settings. Run on a background task.
#[cfg(windows)]
pub fn choose_lyric_color_for_locale(
    initial: &str,
    locale: twilight_win32::Win32Locale,
) -> Result<Option<String>, String> {
    use windows::Win32::{
        Foundation::COLORREF,
        UI::Controls::Dialogs::{
            CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, CommDlgExtendedError,
        },
    };
    let rgb =
        u32::from_str_radix(initial.trim_start_matches('#'), 16).map_err(|e| e.to_string())?;
    let mut custom = [COLORREF(0xffffff); 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        rgbResult: COLORREF((rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    unsafe {
        if ChooseColorW(&mut cc).as_bool() {
            let c = cc.rgbResult.0;
            Ok(Some(format!(
                "#{:02x}{:02x}{:02x}",
                c & 255,
                (c >> 8) & 255,
                (c >> 16) & 255
            )))
        } else {
            let error = CommDlgExtendedError();
            if error.0 == 0 {
                Ok(None)
            } else {
                Err(if locale.is_en() {
                    format!("Unable to open color picker: {}", error.0)
                } else {
                    format!("无法打开颜色选择器：{}", error.0)
                })
            }
        }
    }
}

/// GPUI view + Win32 interaction controller for the `desktop-lyrics` companion window.
pub struct DesktopLyricsWindow {
    pub settings: DesktopLyricsSettingsV3,
    pub session: DesktopLyricsSession,
    pub clock: DesktopLyricsClockSnapshot,
    pub clock_received_at: Instant,
    clock_initialized: bool,
    pub experience_theme: ExperienceWindowTheme,
    pub display_bounds: LogicalRect,
    pub work_area: LogicalRect,
    pub hovering: bool,
    pub hover_entered_at: Option<Instant>,
    pub toolbar_visible: bool,
    keyboard_tools: bool,
    palette_focus: Option<gpui::FocusHandle>,
    keyboard_focus: Option<gpui::FocusHandle>,
    pub locked_hovering: bool,
    pub locked_hover_entered_at: Option<Instant>,
    pub unlock_affordance_visible: bool,
    pub interaction_active: bool,
    pub paused_hidden: bool,
    pub paused_since: Option<Instant>,
    pub palette_menu_open: bool,
    pub dragging: bool,
    /// Grabbed point in the window and window size.
    drag_start: Option<((f32, f32), (i32, i32))>,
    pub callbacks: DesktopLyricsCallbacks,
    pub error: Option<String>,
    drag_base: Option<DesktopLyricsSettingsV3>,
    placed_bounds: Option<LogicalRect>,
    placement: Arc<std::sync::atomic::AtomicU64>,
    #[cfg(unix)]
    input_region: crate::unix_overlay::InputRegion,
    #[cfg(windows)]
    hover_tracker: DesktopLyricsHoverTracker,
    last_topmost_guard: Option<Instant>,
    last_applied_win32_cfg: Option<DesktopLyricsWindowConfig>,
    refresh_gate: FrameRefreshGate,
    text_cache: RefCell<lyric_text::Cache>,
}

impl DesktopLyricsWindow {
    pub fn new(
        settings: DesktopLyricsSettingsV3,
        display_bounds: LogicalRect,
        work_area: LogicalRect,
        callbacks: DesktopLyricsCallbacks,
    ) -> Self {
        Self {
            settings: settings.normalized(),
            session: DesktopLyricsSession::default(),
            clock: DesktopLyricsClockSnapshot::default(),
            clock_received_at: Instant::now(),
            clock_initialized: false,
            experience_theme: ExperienceWindowTheme::Default,
            display_bounds,
            work_area,
            hovering: false,
            hover_entered_at: None,
            toolbar_visible: false,
            keyboard_tools: false,
            palette_focus: None,
            keyboard_focus: None,
            locked_hovering: false,
            locked_hover_entered_at: None,
            unlock_affordance_visible: false,
            interaction_active: false,
            paused_hidden: false,
            paused_since: None,
            palette_menu_open: false,
            dragging: false,
            drag_start: None,
            callbacks,
            error: None,
            drag_base: None,
            placed_bounds: None,
            placement: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            #[cfg(unix)]
            input_region: Default::default(),
            #[cfg(windows)]
            hover_tracker: DesktopLyricsHoverTracker::default(),
            last_topmost_guard: None,
            last_applied_win32_cfg: None,
            refresh_gate: FrameRefreshGate::default(),
            text_cache: RefCell::default(),
        }
    }

    /// Builds `WindowOptions` sized & positioned for Desktop or Windows Taskbar placement.
    pub fn window_options(
        settings: &DesktopLyricsSettingsV3,
        display_bounds: LogicalRect,
        work_area: LogicalRect,
    ) -> WindowOptions {
        let bounds = settings.resolve_bounds(display_bounds, work_area);
        let options = companion_popup_window_options(bounds, false, None, false, true, "desktop-lyrics");
        #[cfg(unix)]
        let options = crate::unix_overlay::options(options,
            settings.always_on_top || settings.placement == DesktopLyricsPlacement::Taskbar, false);
        options
    }

    pub fn effective_settings(&self) -> DesktopLyricsSettingsV3 {
        self.settings
            .effective_for_bounds(self.display_bounds, self.work_area)
    }

    pub fn update_settings(&mut self, settings: DesktopLyricsSettingsV3) {
        self.settings = settings.normalized();
        if self.settings.locked || self.settings.placement == DesktopLyricsPlacement::Taskbar {
            self.set_hovering(false, Instant::now());
            self.toolbar_visible = false;
            self.palette_menu_open = false;
        } else {
            self.clear_locked_hover();
        }
        self.refresh_pause_hide(Instant::now());
    }

    pub fn accept_settings(&mut self, settings: DesktopLyricsSettingsV3) {
        if !self.dragging && self.settings != settings {
            self.update_settings(settings);
        }
    }

    fn commit_settings(&mut self, next: DesktopLyricsSettingsV3) {
        let base = self
            .drag_base
            .take()
            .unwrap_or_else(|| self.settings.clone());
        if let Some(persist) = &self.callbacks.persist {
            let receipt = persist(&base, &next);
            self.error = receipt.error;
            self.update_settings(receipt.current);
        } else {
            self.update_settings(next.clone());
            self.emit_patch(next);
        }
    }

    pub fn set_session(&mut self, session: DesktopLyricsSession) {
        if session.session_id != self.session.session_id {
            self.clock = DesktopLyricsClockSnapshot::default();
            self.clock_initialized = false;
            self.clock_received_at = Instant::now();
        }
        self.session = session;
    }

    /// Applies the ordered clock update and reports whether it affects the display.
    pub fn push_clock(&mut self, next: DesktopLyricsClockSnapshot) -> bool {
        if self.clock_initialized
            && (next.epoch < self.clock.epoch
                || (next.epoch == self.clock.epoch && next.sequence <= self.clock.sequence))
        {
            return false;
        }
        let clock_advanced = !self.clock_initialized
            || next.state != self.clock.state
            || next.epoch != self.clock.epoch
            || next.position_ms != self.clock.position_ms
            || next.rate != self.clock.rate;
        let changed = clock_advanced || next.state == DesktopLyricsTransportState::Playing;
        self.clock = next;
        self.clock_initialized = true;
        if clock_advanced {
            self.clock_received_at = Instant::now();
        }
        self.refresh_pause_hide(Instant::now());
        changed
    }

    /// Interpolates live lyric clock position in milliseconds (`position_ms + lyric_offset_ms`).
    pub fn current_position_ms(&self, now: Instant) -> f64 {
        let base = match self.clock.state {
            DesktopLyricsTransportState::Playing => {
                // Cap extrapolation to 250ms so lyrics pause and wait if audio stalls/buffers.
                let elapsed_ms = (now.duration_since(self.clock_received_at).as_secs_f64() * 1000.0).min(250.0);
                self.clock.position_ms + elapsed_ms * self.clock.rate.max(0.0)
            }
            _ => self.clock.position_ms,
        };
        (base + self.session.lyric_offset_ms as f64).max(0.0)
    }

    /// Builds Win32 click-through / topmost flags matching `desktopLyrics.ts`.
    pub fn current_win32_config(&self) -> DesktopLyricsWindowConfig {
        let eff = self.effective_settings();
        DesktopLyricsWindowConfig {
            taskbar: eff.placement == DesktopLyricsPlacement::Taskbar,
            always_on_top: eff.always_on_top,
            locked: eff.locked,
            interaction_active: self.interaction_active,
            paused_hidden: self.paused_hidden,
        }
    }

    /// Advances hover-toolbar `500ms` reveal, locked `500ms` unlock affordance, `hideWhenPaused`
    /// (`6s`), `120ms` Win32 cursor poll, and `500ms` taskbar topmost guard.
    pub fn tick_timers(&mut self, now: Instant, local_cursor_xy: Option<(i32, i32)>) {
        let eff = self.effective_settings();
        let is_taskbar = eff.placement == DesktopLyricsPlacement::Taskbar;

        if !is_taskbar
            && self.hovering
            && !self.toolbar_visible
            && let Some(entered) = self.hover_entered_at
            && now.duration_since(entered)
                >= Duration::from_millis(DESKTOP_LYRICS_TOOLBAR_HOVER_DELAY_MS)
        {
            self.toolbar_visible = true;
        }

        if eff.locked
            && !is_taskbar
            && self.locked_hovering
            && !self.unlock_affordance_visible
            && let Some(entered) = self.locked_hover_entered_at
            && now.duration_since(entered)
                >= Duration::from_millis(DESKTOP_LYRICS_LOCKED_HOVER_DELAY_MS)
        {
            self.unlock_affordance_visible = true;
        }

        if eff.locked
            && !is_taskbar
            && self.unlock_affordance_visible
            && let Some((cx_px, cy_px)) = local_cursor_xy
        {
            let rect = unlock_target(eff.window_width, eff.window_height, eff.writing_mode);
            self.interaction_active = cx_px >= rect.x
                && cx_px < rect.x + rect.width
                && cy_px >= rect.y
                && cy_px < rect.y + rect.height;
        } else if !eff.locked {
            self.interaction_active = false;
        }

        self.refresh_pause_hide(now);
    }

    /// Updates hover entry/exit state (for unlocked floating window).
    pub fn set_hovering(&mut self, hovering: bool, now: Instant) {
        let hovering = hovering && !self.settings.locked
            && self.settings.placement != DesktopLyricsPlacement::Taskbar;
        if self.hovering == hovering {
            return;
        }
        self.hovering = hovering;
        if hovering {
            self.hover_entered_at = Some(now);
            self.paused_hidden = false;
            self.paused_since = None;
        } else {
            self.hover_entered_at = None;
            if !self.keyboard_tools {
                self.toolbar_visible = false;
                self.palette_menu_open = false;
            }
            self.refresh_pause_hide(now);
        }
    }

    /// Updates locked cursor presence detected by the `120ms` Win32 poll.
    pub fn set_locked_hovering(&mut self, inside: bool, now: Instant) {
        if inside == self.locked_hovering {
            return;
        }
        self.locked_hovering = inside;
        if inside {
            self.locked_hover_entered_at = Some(now);
        } else {
            self.clear_locked_hover();
        }
    }

    fn clear_locked_hover(&mut self) {
        self.locked_hovering = false;
        self.locked_hover_entered_at = None;
        self.unlock_affordance_visible = false;
        self.interaction_active = false;
    }

    fn refresh_pause_hide(&mut self, now: Instant) {
        let eff = self.effective_settings();
        let playing = self.clock.state == DesktopLyricsTransportState::Playing;
        if !eff.hide_when_paused || playing || self.hovering || self.keyboard_tools {
            self.paused_hidden = false;
            self.paused_since = None;
            return;
        }
        let start = *self.paused_since.get_or_insert(now);
        let delay = Duration::from_secs(u64::from(eff.pause_hide_delay_seconds));
        if now.duration_since(start) >= delay {
            self.paused_hidden = true;
        }
    }

    /// Synchronizes Win32 click-through, taskbar topmost Z-order, and `120ms` cursor hover poll.
    #[cfg(target_os = "windows")]
    pub fn sync_native_win32(&mut self, window: &Window) {
        let Some(hwnd) = extract_win32_hwnd(window) else {
            return;
        };
        let now = Instant::now();
        let eff = self.effective_settings();
        if let Some(inside) = self.hover_tracker.poll(
            hwnd,
            eff.locked && eff.placement == DesktopLyricsPlacement::Desktop,
        ) {
            self.set_locked_hovering(inside, now);
        }
        if eff.locked {
            use windows::Win32::{
                Foundation::POINT, Graphics::Gdi::ScreenToClient,
                UI::WindowsAndMessaging::GetCursorPos,
            };
            let mut cursor = POINT::default();
            unsafe {
                if GetCursorPos(&mut cursor).is_ok() && ScreenToClient(hwnd, &mut cursor).as_bool()
                {
                    let scale = window.scale_factor();
                    self.tick_timers(
                        now,
                        Some((
                            (cursor.x as f32 / scale).round() as i32,
                            (cursor.y as f32 / scale).round() as i32,
                        )),
                    );
                }
            }
        }
        if eff.placement == DesktopLyricsPlacement::Taskbar {
            let needs_guard = self.last_topmost_guard.is_none_or(|prev| {
                now.duration_since(prev) >= Duration::from_millis(TASKBAR_TOPMOST_GUARD_INTERVAL_MS)
            });
            if needs_guard {
                self.last_topmost_guard = Some(now);
                let _ = enforce_taskbar_topmost(hwnd);
            }
        }
        let cfg = self.current_win32_config();
        if self.last_applied_win32_cfg != Some(cfg) {
            let _ = apply_desktop_lyrics_window_styles(hwnd, cfg);
            self.last_applied_win32_cfg = Some(cfg);
        }
    }

    #[cfg(unix)]
    fn sync_overlay(&mut self, window: &Window, now: Instant) {
        use crate::unix_overlay::{Input, level};
        let cfg = self.current_win32_config();
        if self.last_applied_win32_cfg.map(|old| old.effective_always_on_top()) != Some(cfg.effective_always_on_top()) {
            level(window, cfg.effective_always_on_top(), false);
        }
        self.last_applied_win32_cfg = Some(cfg);
        let input = if cfg.paused_hidden || cfg.taskbar {
            self.clear_locked_hover();
            Input::Empty
        } else if cfg.locked {
            let size = window.bounds().size;
            let rect = unlock_target(size.width.as_f32().round() as i32, size.height.as_f32().round() as i32, self.settings.writing_mode);
            // Wayland only supplies motion inside the input region. Keep the unlock target live.
            let wayland = matches!(raw_window_handle::HasWindowHandle::window_handle(window).ok().map(|h| h.as_raw()),
                Some(raw_window_handle::RawWindowHandle::Wayland(_)));
            if wayland {
                self.set_locked_hovering(window.is_window_hovered(), now);
            } else if self.last_topmost_guard.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS)) {
                self.last_topmost_guard = Some(now);
                let p = window.platform_mouse_position();
                self.set_locked_hovering(gpui::Bounds::new(gpui::Point::default(), size).contains(&p), now);
            }
            if wayland || self.unlock_affordance_visible {
                Input::Rounded(rect, 0)
            } else {
                Input::Empty
            }
        } else {
            self.clear_locked_hover();
            Input::Full
        };
        self.input_region.apply(window, input);
    }

    fn finish_window_drag(&mut self) -> bool {
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        self.drag_start = None;
        self.commit_settings(self.settings.clone());
        if let Some(cb) = &self.callbacks.on_bounds_committed {
            cb(LogicalRect::new(
                self.settings.window_x,
                self.settings.window_y,
                self.settings.window_width,
                self.settings.window_height,
            ));
        }
        true
    }

    fn emit_patch(&self, updated: DesktopLyricsSettingsV3) {
        if let Some(cb) = &self.callbacks.on_settings_patch {
            cb(updated);
        }
    }

    fn emit_transport(&self, action: DesktopLyricsTransportAction) {
        if let Some(cb) = &self.callbacks.on_transport {
            cb(action);
        }
    }

    fn placeholder_label(&self, locale: UiLocale) -> Option<&'static str> {
        if self.session.track.is_none() || self.session.status == DesktopLyricsStatus::Idle {
            return Some(l(locale, "等待播放", "Waiting for playback"));
        }
        match self.session.status {
            DesktopLyricsStatus::Loading => Some(l(locale, "正在获取歌词…", "Loading lyrics…")),
            DesktopLyricsStatus::Error => {
                Some(l(locale, "歌词加载失败", "Failed to load lyrics"))
            }
            DesktopLyricsStatus::Empty => {
                Some(l(locale, "纯音乐，请欣赏", "Instrumental, enjoy the music"))
            }
            _ if self.session.lines.is_empty() => {
                Some(l(locale, "纯音乐，请欣赏", "Instrumental, enjoy the music"))
            }
            _ => None,
        }
    }

    fn resolved_visual_palette(
        &self,
        eff: &DesktopLyricsSettingsV3,
    ) -> ResolvedLyricsVisualPalette {
        if let Some(rhine) = self.experience_theme.palette() {
            return ResolvedLyricsVisualPalette {
                active: rhine.accent_hsla(),
                active_end: rhine.accent_hsla(),
                inactive: rhine.muted_hsla(),
                board_bg: rhine.panel_hsla(),
                board_border: rhine.line_hsla(),
                toolbar_bg: rhine.panel_hsla(),
                toolbar_text: rhine.ink_hsla(),
                corner_radius: rhine.corner_radius_px,
                outline_px: 0.0,
                shadow_alpha: 0.0,
                font_family: "MiSans".into(),
            };
        }

        let (active_hex, inactive_hex) = eff.palette_colors();
        let active_end_hex = mix_hex_colors(&active_hex, "#ffffff", 0.48);
        let board_alpha_raw = f32::from(eff.background_opacity) / 100.0;
        let board_alpha =
            if self.hovering && eff.writing_mode == DesktopLyricsWritingMode::Horizontal {
                board_alpha_raw.max(0.50)
            } else if self.hovering {
                board_alpha_raw
            } else {
                0.0
            };
        let board_border = if self.hovering {
            hsla_from_rgb_u8(255, 255, 255, 0.14)
        } else {
            Hsla::transparent_black()
        };
        let corner_radius = match eff.writing_mode {
            DesktopLyricsWritingMode::Horizontal => 26.0,
            DesktopLyricsWritingMode::Vertical => 18.0,
        };
        ResolvedLyricsVisualPalette {
            active: css_to_hsla(&active_hex, 1.0),
            active_end: css_to_hsla(&active_end_hex, 1.0),
            inactive: css_to_hsla(&inactive_hex, f32::from(eff.inactive_opacity) / 100.0),
            board_bg: hsla_from_rgb_u8(16, 18, 24, board_alpha),
            board_border,
            toolbar_bg: hsla_from_rgb_u8(20, 22, 28, 0.90),
            toolbar_text: hsla_from_rgb_u8(255, 255, 255, 0.92),
            corner_radius,
            outline_px: if eff.text_outline { 1.0 } else { 0.0 },
            shadow_alpha: (f32::from(eff.shadow_strength) / 100.0) * 0.72,
            font_family: normalize_font_family_stack(
                eff.resolved_font_family
                    .as_deref()
                    .unwrap_or(&eff.font_family),
            )
            .into(),
        }
    }

    fn render_line(
        &self,
        line: &DesktopLyricsLine,
        active: bool,
        next_start: Option<i64>,
        pos_ms: f64,
        eff: &DesktopLyricsSettingsV3,
        pal: &ResolvedLyricsVisualPalette,
        window: &mut Window,
    ) -> Div {
        let taskbar = eff.placement == DesktopLyricsPlacement::Taskbar;
        let annotation_scale = if taskbar { 0.65 } else { 0.5 };
        let annotation_gap = if taskbar { 2.0 } else { 3.0 };
        let annotation_alpha = if taskbar { 0.85 } else { 0.58 };
        let vertical = eff.writing_mode == DesktopLyricsWritingMode::Vertical;
        let measure = |text: &str, size: f32, weight: u16| {
            let mut font = gpui::font(pal.font_family.clone());
            font.weight = FontWeight(weight as f32);
            lyric_text::extent(text, &font, size, vertical, window)
        };
        let mut extent: f32 = if active && !line.words.is_empty() {
            line.words
                .iter()
                .map(|word| measure(&word.text, eff.font_size, eff.font_weight))
                .sum()
        } else {
            measure(&line.text, eff.font_size, eff.font_weight)
        };
        for (shown, text) in [
            (eff.translation_visible, &line.translation),
            (eff.romanization_visible, &line.romanization),
        ] {
            if shown && let Some(text) = text.as_deref() {
                extent = extent.max(
                    measure(text, eff.font_size * annotation_scale, 500)
                        + if vertical { 3.0 } else { 0.0 },
                );
            }
        }
        let available = if vertical {
            f32::from(window.viewport_size().height) - 34.0
        } else {
            f32::from(window.viewport_size().width)
                - if eff.placement == DesktopLyricsPlacement::Taskbar {
                    18.0
                } else {
                    62.0
                }
        };
        let available = available.max(1.);
        let scale = desktop_lyrics_fit_scale(extent, available);
        let vertical_slot_width = eff.font_size * 1.08
            + [
                (eff.translation_visible, &line.translation),
                (eff.romanization_visible, &line.romanization),
            ]
            .iter()
            .filter(|(shown, text)| *shown && text.as_deref().is_some_and(|s| !s.trim().is_empty()))
            .count() as f32
                * eff.font_size
                * 0.54;
        let mut fitted = eff.clone();
        fitted.font_size *= scale;
        let mut palette = pal.clone();
        palette.outline_px *= scale;
        let eff = &fitted;
        let pal = &palette;
        let progress = if active && !vertical {
            line_scroll_progress(line, next_start, self.clock.duration_ms, pos_ms)
        } else {
            0.
        };
        let content_extent = if vertical { extent * scale } else { available };
        let clipped = extent * scale > available + 1.0;
        let fade = (vertical && clipped).then_some(content_extent);
        let mut col = div().flex().justify_center();
        let mut content = div().flex().flex_shrink_0();
        if vertical {
            col = col
                .w(px(vertical_slot_width))
                .when(clipped, |col| {
                    // Clip long runs at the top and bottom, but leave a glyph's
                    // breadth on each side without changing the column spacing.
                    let bleed = eff.font_size;
                    col.w(px(vertical_slot_width + 2. * bleed))
                        .mx(px(-bleed))
                        .overflow_hidden()
                })
                .flex_shrink_0()
                .h_full()
                .flex_col()
                .items_center();
            content = content
                .flex_row_reverse()
                .h(px(content_extent))
                .items_start();
        } else {
            col = col.w_full().flex_1().min_h_0().flex_col();
            content = content
                .flex_col()
                .gap(px(annotation_gap * scale))
                .w(px(content_extent));
            content = match eff.text_align {
                DesktopLyricsTextAlign::Left => content.items_start(),
                DesktopLyricsTextAlign::Right => content.items_end(),
                _ => content.items_center(),
            };
        }
        let mut main_font = gpui::font(pal.font_family.clone());
        main_font.weight = FontWeight(eff.font_weight as f32);
        let mut highlight = None;
        let main_extent = if active && !line.words.is_empty() {
            let mut width = 0.;
            let mut sung = 0.;
            for word in &line.words {
                let advance = lyric_text::extent(&word.text, &main_font, eff.font_size, vertical, window);
                width += advance;
                sung += advance * word_karaoke_progress(word, pos_ms) as f32;
            }
            highlight = Some(sung);
            width
        } else {
            lyric_text::extent(&line.text, &main_font, eff.font_size, vertical, window)
        };
        let aligned_offset = |available: f32, measured: f32| match eff.text_align {
            DesktopLyricsTextAlign::Left => 0.0,
            DesktopLyricsTextAlign::Right => (available - measured).max(0.0),
            _ => (available - measured).max(0.0) / 2.0,
        };
        let main_offset = if vertical {
            aligned_offset(content_extent, main_extent)
        } else {
            0.0
        };
        let mut primary = self.render_primary_lyric_text(
            line,
            active,
            pos_ms,
            eff,
            pal,
            fade.map(|extent| (main_offset, extent)),
            window,
        );
        let mut scrolling = main_extent > available + 1.;
        if vertical {
            primary = div()
                .relative()
                .w(px(eff.font_size * 1.08))
                .h(px(content_extent))
                .child(div().absolute().top(px(main_offset)).child(primary));
        } else {
            let scroll = horizontal_scroll(main_extent, available, progress, highlight);
            primary = horizontal_row(primary, main_extent, eff.font_size * 1.08, available, scroll);
        }
        content = content.child(primary);
        for (shown, text) in [
            (eff.translation_visible, &line.translation),
            (eff.romanization_visible, &line.romanization),
        ] {
            if shown && let Some(text) = text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let mut font = gpui::font(pal.font_family.clone());
                font.weight = FontWeight::MEDIUM;
                let annotation_extent = lyric_text::extent(
                    text,
                    &font,
                    eff.font_size * annotation_scale,
                    vertical,
                    window,
                );
                let annotation_available =
                    (content_extent - if vertical { 3.0 * scale } else { 0.0 }).max(0.0);
                let offset = aligned_offset(annotation_available, annotation_extent);
                let bitmap = self.text_cache.borrow_mut().get(
                    text,
                    lyric_text::Style {
                        font,
                        size: eff.font_size * annotation_scale,
                        height: eff.font_size * annotation_scale * 1.08,
                        vertical,
                        color: hsla_from_rgb_u8(255, 255, 255, annotation_alpha),
                        end_color: None,
                        outline: 0.0,
                        shadow: pal.shadow_alpha,
                        shadow_blur: 10.0,
                        scale: window.scale_factor(),
                        fade: fade.map(|extent| {
                            (offset + if vertical { 3.0 * scale } else { 0.0 }, extent)
                        }),
                    },
                    window,
                );
                let mut annotation = bitmap.element();
                if vertical {
                    annotation = div()
                        .relative()
                        .w(px(bitmap.width))
                        .h(px(annotation_available))
                        .mt(px(3.0 * scale))
                        .child(div().absolute().top(px(offset)).child(annotation));
                } else {
                    scrolling |= bitmap.width > available + 1.;
                    let scroll = horizontal_scroll(bitmap.width, available, progress, None);
                    annotation = horizontal_row(annotation, bitmap.width, bitmap.height, available, scroll);
                }
                content = content.child(annotation);
            }
        }
        if active && !vertical && scrolling && progress < 1.
            && self.clock.state == DesktopLyricsTransportState::Playing && window.is_visible()
        {
            window.request_animation_frame();
        }
        col.child(content)
    }

    fn render_primary_lyric_text(
        &self,
        line: &DesktopLyricsLine,
        active: bool,
        pos_ms: f64,
        eff: &DesktopLyricsSettingsV3,
        pal: &ResolvedLyricsVisualPalette,
        fade: Option<(f32, f32)>,
        window: &Window,
    ) -> Div {
        let vertical = eff.writing_mode == DesktopLyricsWritingMode::Vertical;
        let mut font = gpui::font(pal.font_family.clone());
        font.weight = FontWeight(eff.font_weight as f32);
        let style = lyric_text::Style {
            font,
            size: eff.font_size,
            height: eff.font_size * 1.08,
            vertical,
            color: if active { pal.active } else { pal.inactive },
            end_color: None,
            outline: pal.outline_px,
            shadow: pal.shadow_alpha,
            shadow_blur: 10.0,
            scale: window.scale_factor(),
            fade,
        };
        let mut row = div().flex().flex_shrink_0().items_center();
        if vertical {
            row = row.flex_col();
        }
        if !active || line.words.is_empty() {
            return row.child(
                self.text_cache
                    .borrow_mut()
                    .get(&line.text, style, window)
                    .element(),
            );
        }
        // Both native glyph surfaces remain cached while playback only changes the clip.
        let mut offset = 0.0;
        for word in &line.words {
            let progress = word_karaoke_progress(word, pos_ms) as f32;
            let mut base_style = style.clone();
            base_style.color = pal.inactive;
            base_style.fade = fade.map(|(start, extent)| (start + offset, extent));
            let base = self
                .text_cache
                .borrow_mut()
                .get(&word.text, base_style.clone(), window);
            let mut word_box = div()
                .relative()
                .flex()
                .flex_shrink_0()
                .child(base.element());
            let mut fill_style = base_style;
            fill_style.color = pal.active;
            fill_style.end_color = Some(pal.active_end);
            // The base owns the full shadow and outline, regardless of playback.
            fill_style.shadow = 0.;
            fill_style.outline = 0.;
            let highlight = self
                .text_cache
                .borrow_mut()
                .get(&word.text, fill_style, window);
            if progress > 0. {
                word_box = word_box.child(highlight.highlight(progress, vertical));
            }
            offset += if vertical { base.height } else { base.width };
            row = row.child(word_box);
        }
        row
    }

    fn render_toolbar(
        &self,
        eff: &DesktopLyricsSettingsV3,
        pal: &ResolvedLyricsVisualPalette,
        locale: UiLocale,
        cx: &mut Context<Self>,
    ) -> Div {
        let rhine = self.experience_theme.is_active();
        let is_vertical = eff.writing_mode == DesktopLyricsWritingMode::Vertical;
        let is_playing = self.clock.state == DesktopLyricsTransportState::Playing;
        let play_icon = if is_playing { '\u{e39e}' } else { '\u{e3d0}' };
        let toolbar_bg = if rhine {
            pal.toolbar_bg
        } else {
            hsla_from_rgb_u8(17, 19, 25, 0.88)
        };
        let toolbar_border = if rhine {
            pal.board_border
        } else {
            hsla_from_rgb_u8(255, 255, 255, 0.14)
        };
        let pill_radius = if rhine { 2.0 } else { 999.0 };
        let btn_radius = if rhine { 2.0 } else { 999.0 };
        let hover_fill = hsla_from_rgb_u8(255, 255, 255, 0.14);
        let active_fill = hsla_from_rgb_u8(255, 255, 255, 0.18);
        let icon_fg = pal.toolbar_text;
        let focus_color = pal.active;
        let accent_swatch = css_to_hsla(eff.accent_color.as_deref().unwrap_or("#7aa2ff"), 1.0);

        let icon_pill = |id: &'static str, slot: char, active: bool| {
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(match id {
                    "dl-prev" => l(locale, "上一首", "Previous track"),
                    "dl-play" if is_playing => l(locale, "暂停", "Pause"),
                    "dl-play" => l(locale, "播放", "Play"),
                    "dl-next" => l(locale, "下一首", "Next track"),
                    "dl-lock" => l(locale, "锁定桌面歌词", "Lock desktop lyrics"),
                    _ => id,
                })
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_2().border_color(focus_color))
                .size(px(30.0))
                .rounded(px(btn_radius))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(if active {
                    active_fill
                } else {
                    Hsla::transparent_black()
                })
                .hover(move |s| s.bg(hover_fill))
                .child(lyric_toolbar_icon(slot, icon_fg))
        };

        let text_pill = |id: &'static str, label: &'static str, active: bool| {
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(match id {
                    "dl-font-minus" => l(locale, "减小字号", "Decrease font size"),
                    "dl-font-plus" => l(locale, "增大字号", "Increase font size"),
                    "dl-translate" => l(locale, "显示翻译", "Toggle translation"),
                    _ => label,
                })
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_2().border_color(focus_color))
                .size(px(30.0))
                .rounded(px(btn_radius))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(icon_fg)
                .cursor_pointer()
                .bg(if active {
                    active_fill
                } else {
                    Hsla::transparent_black()
                })
                .hover(move |s| s.bg(hover_fill))
                .child(label)
        };

        let divider = || {
            if is_vertical {
                div()
                    .w(px(18.0))
                    .h(px(1.0))
                    .my(px(3.0))
                    .bg(hsla_from_rgb_u8(255, 255, 255, 0.16))
            } else {
                div()
                    .w(px(1.0))
                    .h(px(18.0))
                    .mx(px(3.0))
                    .bg(hsla_from_rgb_u8(255, 255, 255, 0.16))
            }
        };

        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .rounded(px(if rhine {
                2.0
            } else if is_vertical {
                14.0
            } else {
                pill_radius
            }))
            .bg(toolbar_bg)
            .border_1()
            .border_color(toolbar_border)
            .text_color(icon_fg)
            .shadow(vec![BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.34),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(28.0),
                spread_radius: px(0.0),
                inset: false,
            }]);
        bar = if is_vertical {
            bar.flex_col().px(px(4.0)).py(px(6.0))
        } else {
            bar.px(px(6.0)).py(px(4.0))
        };

        let mut palette_anchor = div().relative().child(
            div()
                .id("dl-palette-btn")
                .role(gpui::Role::Button)
                .aria_label(l(locale, "歌词配色", "Lyrics palette"))
                .track_focus(
                    self.palette_focus
                        .as_ref()
                        .expect("render initialized palette focus"),
                )
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_2().border_color(focus_color))
                .size(px(30.))
                .rounded(px(btn_radius))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(if self.palette_menu_open {
                    active_fill
                } else {
                    Hsla::transparent_black()
                })
                .hover(move |s| s.bg(hover_fill))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.palette_menu_open = !this.palette_menu_open;
                    cx.notify();
                }))
                .child(lyric_toolbar_icon('\u{e6c8}', icon_fg)),
        );
        if self.palette_menu_open {
            let swatches = [
                (
                    DesktopLyricsPalette::Accent,
                    l(locale, "封面强调色", "Cover accent"),
                    accent_swatch,
                ),
                (
                    DesktopLyricsPalette::Sunset,
                    l(locale, "落日晖", "Sunset"),
                    css_to_hsla("#f3a6a6", 1.),
                ),
                (
                    DesktopLyricsPalette::Twilight,
                    "Twilight",
                    css_to_hsla("#7aa2ff", 1.),
                ),
                (
                    DesktopLyricsPalette::Warm,
                    l(locale, "暖白", "Warm White"),
                    css_to_hsla("#ffd27a", 1.),
                ),
                (
                    DesktopLyricsPalette::Custom,
                    l(locale, "自定义", "Custom"),
                    css_to_hsla(&eff.custom_active_color, 1.),
                ),
            ];
            let mut menu = div()
                .absolute()
                .w(px(142.))
                .p(px(5.))
                .rounded(px(if rhine { 2. } else { 13. }))
                .bg(if rhine {
                    toolbar_bg
                } else {
                    hsla_from_rgb_u8(17, 19, 25, 0.96)
                })
                .border_1()
                .border_color(toolbar_border)
                .shadow(vec![BoxShadow {
                    color: hsla_from_rgb_u8(0, 0, 0, 0.38),
                    offset: point(px(0.), px(14.)),
                    blur_radius: px(30.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .flex()
                .flex_col();
            menu = if is_vertical {
                menu.left(px(36.)).top(px(-66.))
            } else {
                menu.left(px(-56.)).top(px(36.))
            };
            for (idx, (pid, label, swatch)) in swatches.into_iter().enumerate() {
                let trigger = self.palette_focus.clone();
                menu = menu.child(
                    div()
                        .id(("dl-pal", idx))
                        .role(gpui::Role::Button)
                        .aria_label(label)
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.border_2().border_color(focus_color))
                        .w_full()
                        .h(px(30.))
                        .px(px(7.))
                        .rounded(px(if rhine { 2. } else { 9. }))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(12.))
                        .text_color(icon_fg)
                        .cursor_pointer()
                        .bg(if eff.palette == pid {
                            active_fill
                        } else {
                            Hsla::transparent_black()
                        })
                        .hover(move |s| s.bg(hover_fill))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            let mut next = this.settings.clone();
                            next.palette = pid;
                            this.palette_menu_open = false;
                            this.commit_settings(next);
                            // The selected swatch is removed; return to its trigger rather than losing focus.
                            if let Some(trigger) = &trigger {
                                w.focus(trigger, cx);
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(12.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(swatch)
                                .border_1()
                                .border_color(hsla_from_rgb_u8(255, 255, 255, 0.42)),
                        )
                        .child(label),
                );
            }
            palette_anchor = palette_anchor.child(menu);
        }

        bar = bar
            .child(
                icon_pill("dl-prev", '\u{e5a4}', false).on_click(cx.listener(|this, _, _, cx| {
                    this.emit_transport(DesktopLyricsTransportAction::Previous);
                    cx.notify();
                })),
            )
            .child(icon_pill("dl-play", play_icon, false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.emit_transport(DesktopLyricsTransportAction::PlayPause);
                    cx.notify();
                },
            )))
            .child(
                icon_pill("dl-next", '\u{e5a6}', false).on_click(cx.listener(|this, _, _, cx| {
                    this.emit_transport(DesktopLyricsTransportAction::Next);
                    cx.notify();
                })),
            )
            .child(divider())
            .child(
                text_pill("dl-font-minus", "A−", false).on_click(cx.listener(|this, _, _, cx| {
                    let mut next = this.settings.clone();
                    next.font_size = (next.font_size - 2.0).clamp(20.0, 64.0);
                    this.commit_settings(next);
                    cx.notify();
                })),
            )
            .child(text_pill("dl-font-plus", "A+", false).on_click(cx.listener(
                |this, _, _, cx| {
                    let mut next = this.settings.clone();
                    next.font_size = (next.font_size + 2.0).clamp(20.0, 64.0);
                    this.commit_settings(next);
                    cx.notify();
                },
            )))
            .child(palette_anchor)
            .child(
                text_pill(
                    "dl-translate",
                    l(locale, "译", "Tr"),
                    eff.translation_visible,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let mut next = this.settings.clone();
                    next.translation_visible = !next.translation_visible;
                    this.commit_settings(next);
                    cx.notify();
                })),
            )
            .child(
                icon_pill("dl-lock", '\u{e2fa}', false).on_click(cx.listener(|this, _, _, cx| {
                    let mut next = this.settings.clone();
                    next.locked = true;
                    this.commit_settings(next);
                    cx.notify();
                })),
            )
            .child(
                div()
                    .id("dl-close")
                    .role(gpui::Role::Button)
                    .aria_label(l(locale, "关闭桌面歌词", "Close desktop lyrics"))
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_2().border_color(focus_color))
                    .size(px(30.0))
                    .rounded(px(btn_radius))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla_from_rgb_u8(255, 107, 107, 0.22)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let mut next = this.settings.clone();
                        next.enabled = false;
                        this.commit_settings(next);
                        if this.error.is_none() {
                            if let Some(cb) = &this.callbacks.on_close {
                                cb();
                            }
                        }
                        cx.notify();
                    }))
                    .child(lyric_toolbar_icon('\u{e4f6}', icon_fg)),
            );

        if !is_vertical
            && let Some(song_label) = self.session.track.as_ref().and_then(|t| {
                let title = t.title.trim();
                let artist = t.artist.trim();
                if title.is_empty() {
                    None
                } else if artist.is_empty() {
                    Some(title.to_string())
                } else {
                    Some(format!("{title} · {artist}"))
                }
            })
        {
            return div().flex().flex_col().items_center().child(bar).child(
                div()
                    .mt(px(4.0))
                    .max_w(px(360.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla_from_rgb_u8(255, 255, 255, 0.55))
                    .truncate()
                    .child(song_label),
            );
        }

        bar
    }
}

fn lyric_toolbar_icon(glyph: char, color: Hsla) -> Div {
    div()
        .size(px(12.))
        .font_family("Phosphor")
        .font_weight(FontWeight::NORMAL)
        .text_size(px(12.))
        .line_height(px(12.))
        .text_color(color)
        .child(glyph.to_string())
}

#[derive(Clone)]
struct ResolvedLyricsVisualPalette {
    active: Hsla,
    active_end: Hsla,
    inactive: Hsla,
    board_bg: Hsla,
    board_border: Hsla,
    toolbar_bg: Hsla,
    toolbar_text: Hsla,
    corner_radius: f32,
    outline_px: f32,
    shadow_alpha: f32,
    font_family: SharedString,
}

impl Render for DesktopLyricsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.text_cache.borrow_mut().begin();
        self.palette_focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true));
        let keyboard_focus = self
            .keyboard_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        if window.focused(cx).is_none() {
            window.focus(&keyboard_focus, cx);
        }
        // The saved position names the monitor; the window itself may still be on its way there.
        // A Wayland layer surface stays on the output it was opened on.
        let display = if cfg!(target_os = "linux")
            && self.settings.placement != DesktopLyricsPlacement::Taskbar
        {
            window.display(cx)
        } else {
            self.settings.display(cx)
        };
        if let Some(display) = &display {
            self.display_bounds = companion_drag::logical(display.bounds());
            self.work_area = companion_drag::logical(display.visible_bounds());
        }
        if !self.dragging {
            let bounds = self
                .settings
                .resolve_bounds(self.display_bounds, self.work_area);
            if self.placed_bounds != Some(bounds) {
                self.placed_bounds = Some(bounds);
                let scale = display.map_or(window.scale_factor(), |d| companion_drag::scale(&*d));
                companion_drag::place(window, bounds, scale, &self.placement, cx);
            }
        }
        #[cfg(target_os = "windows")]
        self.sync_native_win32(window);

        let now = Instant::now();
        self.tick_timers(now, None);
        #[cfg(unix)]
        self.sync_overlay(window, now);

        // Cursor polling can stay at 120ms; an active word wipe needs frame-rate updates.
        let karaoke_active = self.clock.state == DesktopLyricsTransportState::Playing
            && find_active_lyric_index(&self.session.lines, self.current_position_ms(now))
                .try_into()
                .ok()
                .and_then(|index: usize| self.session.lines.get(index))
                .is_some_and(|line| !line.words.is_empty());
        if karaoke_active && window.is_visible() {
            window.request_animation_frame();
        } else if self.clock.state == DesktopLyricsTransportState::Playing
            || self.hovering
            || (self.settings.locked && !self.paused_hidden)
            || (cfg!(windows) && self.settings.placement == DesktopLyricsPlacement::Taskbar)
            || (self.settings.hide_when_paused && !self.paused_hidden)
        {
            schedule_gpui_refresh_tick(
                &self.refresh_gate,
                Duration::from_millis(DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS),
                cx,
                |this, window, _cx| {
                    let pos = window.mouse_position();
                    let local_xy = Some((f32::from(pos.x) as i32, f32::from(pos.y) as i32));
                    this.tick_timers(Instant::now(), local_xy);
                },
                window,
            );
        }

        let locale = ActiveLocaleState::current(cx);
        let eff = self.effective_settings();
        let pal = self.resolved_visual_palette(&eff);
        let pos_ms = self.current_position_ms(now);
        let active_idx = find_active_lyric_index(&self.session.lines, pos_ms);
        let next_start = self.session.lines.get((active_idx + 1) as usize).and_then(|l| l.start_ms);
        let slots = resolve_desktop_lyrics_slots(&self.session.lines, active_idx);
        let is_taskbar = eff.placement == DesktopLyricsPlacement::Taskbar;
        let is_vertical = eff.writing_mode == DesktopLyricsWritingMode::Vertical;

        let mut board = div()
            .size_full()
            .rounded(px(pal.corner_radius))
            .bg(pal.board_bg)
            .border_1()
            .border_color(pal.board_border)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();

        if !self.experience_theme.is_active()
            && !is_taskbar
            && ((self.hovering && !eff.locked) || eff.background_opacity > 2)
        {
            board = board.shadow(vec![BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.28),
                offset: point(px(0.0), px(16.0)),
                blur_radius: px(48.0),
                spread_radius: px(0.0),
                inset: false,
            }]);
        }

        board = if is_taskbar {
            board
                .px(px(8.0))
                .py(px(0.0))
                .rounded(px(6.0))
                .bg(Hsla::transparent_black())
        } else if is_vertical {
            board
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w_auto()
                .max_w_full()
                .justify_end()
                .pt(px(16.0))
                .pr(px(12.0))
                .pb(px(16.0))
                .pl(px(54.0))
        } else {
            board.pt(px(38.0)).px(px(30.0)).pb(px(14.0))
        };

        if let Some(placeholder) = self.placeholder_label(locale) {
            board = board.child(
                div()
                    .text_size(px(eff.font_size * 0.72))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hsla_from_rgb_u8(255, 255, 255, 0.64))
                    .child(placeholder),
            );
        } else if eff.display_mode == DesktopLyricsDisplayMode::Single {
            let primary = if slots[0].active || slots[0].line.is_some() && !slots[1].active {
                &slots[0]
            } else {
                &slots[1]
            };
            if let Some(line) = primary.line {
                board = board.child(self.render_line(
                    line,
                    primary.active,
                    next_start,
                    pos_ms,
                    &eff,
                    &pal,
                    window,
                ));
            }
        } else {
            let mut container = div()
                .size_full()
                .flex()
                .gap(px(eff.line_gap))
                .justify_center();
            container = if is_vertical {
                container
                    .w_auto()
                    .h_full()
                    .flex_row_reverse()
                    .gap(px(eff.line_gap.min(12.)))
            } else {
                container.flex_col()
            };
            let ordered = if is_vertical && slots[1].active {
                [&slots[1], &slots[0]]
            } else {
                [&slots[0], &slots[1]]
            };
            for slot in ordered {
                if let Some(line) = slot.line {
                    container = container.child(self.render_line(
                        line,
                        slot.active,
                        next_start,
                        pos_ms,
                        &eff,
                        &pal,
                        window,
                    ));
                }
            }
            board = board.child(container);
        }

        let mut root = div()
            .id("desktop-lyrics-root")
            .track_focus(&keyboard_focus)
            .tab_stop(false)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                let stroke = &event.keystroke;
                if stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform {
                    return;
                }
                if stroke.key == "tab" && this.settings.placement != DesktopLyricsPlacement::Taskbar
                {
                    this.keyboard_tools = true;
                    if this.settings.locked {
                        this.unlock_affordance_visible = true;
                    } else {
                        this.toolbar_visible = true;
                    }
                    let backwards = stroke.modifiers.shift;
                    w.on_next_frame(move |w, cx| {
                        if backwards {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    });
                    this.refresh_pause_hide(Instant::now());
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                } else if stroke.key == "escape" {
                    if this.palette_menu_open {
                        this.palette_menu_open = false;
                        if let Some(trigger) = &this.palette_focus {
                            w.focus(trigger, cx);
                        }
                    } else {
                        this.keyboard_tools = false;
                        this.toolbar_visible = this.hovering;
                        w.blur(cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .overflow_hidden()
            .opacity(if self.paused_hidden { 0.0 } else { 1.0 })
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.set_hovering(*hovered, Instant::now());
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    let eff = this.effective_settings();
                    if eff.locked || eff.placement == DesktopLyricsPlacement::Taskbar {
                        return;
                    }
                    if window.compositor_positions_window() {
                        window.start_window_move();
                        return;
                    }
                    let size = companion_drag::logical(window.bounds());
                    this.drag_base = Some(this.settings.clone());
                    this.dragging = true;
                    this.drag_start = Some((
                        (event.position.x.as_f32(), event.position.y.as_f32()),
                        (size.width, size.height),
                    ));
                    cx.notify();
                }),
            )
            .child(companion_drag::follow_pointer(&cx.entity(), |this, event, window, cx| {
                let Some((grab, (width, height))) = this.drag_start.filter(|_| this.dragging) else {
                    return;
                };
                let Some(screen) = DragScreen::at(window, event.position, cx) else {
                    return;
                };
                let moved = LogicalRect::from_win32_rect(constrain_desktop_lyrics_bounds(
                    screen.follow(grab, width, height).to_win32_rect(),
                    screen.work_area.to_win32_rect(),
                ));
                this.display_bounds = screen.bounds;
                this.work_area = screen.work_area;
                this.placed_bounds = Some(moved);
                this.settings.window_x = moved.x;
                this.settings.window_y = moved.y;
                this.settings.window_display = screen.display;
                companion_drag::place(window, moved, screen.scale, &this.placement, cx);
            }))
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
            .child(board);

        if self.toolbar_visible && !eff.locked && !is_taskbar {
            let toolbar_host = if is_vertical {
                div()
                    .absolute()
                    .left(px(8.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
            } else {
                div()
                    .absolute()
                    .top(px(7.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
            };
            root = root.child(
                toolbar_host
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.render_toolbar(&eff, &pal, locale, cx)),
            );
        }

        if eff.locked && !is_taskbar && self.unlock_affordance_visible {
            let size = window.bounds().size;
            let unlock_rect = unlock_target(size.width.as_f32().round() as i32, size.height.as_f32().round() as i32, eff.writing_mode);
            let rhine = self.experience_theme.is_active();
            root = root.child(
                div()
                    .id("dl-unlock-btn")
                    .role(gpui::Role::Button)
                    .aria_label(l(locale, "解锁桌面歌词", "Unlock desktop lyrics"))
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|s| s.border_2().border_color(Hsla::white()))
                    .absolute()
                    .left(px(unlock_rect.x as f32))
                    .top(px(unlock_rect.y as f32))
                    .size(px(unlock_rect.width as f32))
                    .rounded(px(if rhine { 2.0 } else { 9.0 }))
                    .bg(if rhine {
                        pal.toolbar_bg
                    } else {
                        hsla_from_rgb_u8(16, 18, 24, 0.62)
                    })
                    .border_1()
                    .border_color(if rhine {
                        pal.board_border
                    } else {
                        hsla_from_rgb_u8(255, 255, 255, 0.18)
                    })
                    .shadow(vec![BoxShadow {
                        color: hsla_from_rgb_u8(0, 0, 0, 0.34),
                        offset: point(px(0.0), px(8.0)),
                        blur_radius: px(24.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(hsla_from_rgb_u8(28, 32, 42, 0.84))
                            .border_color(hsla_from_rgb_u8(255, 255, 255, 0.28))
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                        let mut next = this.settings.clone();
                        next.locked = false;
                        this.clear_locked_hover();
                        this.commit_settings(next);
                        // The pointer is already inside, so no hover event will follow.
                        if !event.is_keyboard() {
                            this.set_hovering(true, Instant::now());
                        }
                        cx.notify();
                    }))
                    .child(lyric_toolbar_icon('\u{e306}', pal.toolbar_text)),
            );
        }

        if let Some(error) = &self.error {
            root = root.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .text_size(px(12.))
                    .text_color(hsla_from_rgb_u8(255, 180, 180, 1.))
                    .bg(hsla_from_rgb_u8(16, 18, 24, 0.95))
                    .px(px(12.))
                    .py(px(4.))
                    .child(error.clone()),
            );
        }
        self.text_cache.borrow_mut().finish(cx);
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_clock_publications_do_not_reset_word_progress_and_new_sessions_can_restart() {
        let bounds = LogicalRect::new(0, 0, 1920, 1080);
        let mut view = DesktopLyricsWindow::new(
            DesktopLyricsSettingsV3::default(),
            bounds,
            bounds,
            DesktopLyricsCallbacks::default(),
        );
        view.set_session(DesktopLyricsSession {
            session_id: "one".into(),
            ..Default::default()
        });
        let first = DesktopLyricsClockSnapshot {
            epoch: 9,
            sequence: 5,
            position_ms: 1000.,
            rate: 1.,
            state: DesktopLyricsTransportState::Playing,
            ..Default::default()
        };
        view.push_clock(first);
        let received = view.clock_received_at;
        // A newer publication of the same audio sample must not restart prediction.
        let repeated = DesktopLyricsClockSnapshot { sequence: 6, ..first };
        view.push_clock(repeated);
        assert_eq!(view.clock_received_at, received);
        assert_eq!(view.current_position_ms(received + Duration::from_millis(125)), 1125.);
        assert_eq!(
            view.current_position_ms(received + Duration::from_millis(500)),
            1250.
        );
        view.push_clock(DesktopLyricsClockSnapshot {
            epoch: 8,
            sequence: 99,
            position_ms: 50.,
            ..first
        });
        assert_eq!(view.clock, repeated);
        view.push_clock(DesktopLyricsClockSnapshot { sequence: 7, position_ms: 1500., rate: 2., ..first });
        let resumed = view.clock_received_at;
        assert_eq!(view.current_position_ms(resumed + Duration::from_millis(125)), 1750.);
        assert_eq!(view.current_position_ms(resumed + Duration::from_millis(500)), 2000.);
        view.set_session(DesktopLyricsSession {
            session_id: "two".into(),
            ..Default::default()
        });
        assert_eq!(view.current_position_ms(Instant::now()), 0.);
        view.push_clock(DesktopLyricsClockSnapshot {
            epoch: 0,
            sequence: 0,
            position_ms: 200.,
            ..first
        });
        assert_eq!(view.clock.position_ms, 200.);
    }

    #[test]
    fn desktop_lyrics_bounds_palettes_and_taskbar_clamps() {
        let display = LogicalRect::new(0, 0, 1920, 1080);
        let work_area = LogicalRect::new(0, 0, 1920, 1032);

        let defaults = DesktopLyricsSettingsV3::default();
        assert_eq!(defaults.window_width, 960);
        assert_eq!(defaults.window_height, 196);
        let placed = defaults.resolve_bounds(display, work_area);
        assert_eq!(placed.x, (1920 - 960) / 2);
        assert_eq!(placed.y, 1032 - 196 - 56);
        assert_eq!(placed.width, 960);
        assert_eq!(placed.height, 196);
        let mut wide = defaults.clone();
        wide.window_width = 1920;
        let small_screen = LogicalRect::new(0, 0, 1280, 720);
        let visible = wide.effective_for_bounds(small_screen, small_screen);
        assert_eq!(visible.window_width, 1280);
        assert_eq!(
            unlock_button_rect_in(visible.window_width, visible.window_height).x,
            625
        );

        // Taskbar placement forces horizontal locked single-line geometry inside taskbar band.
        let mut tb_cfg = defaults.clone();
        tb_cfg.placement = DesktopLyricsPlacement::Taskbar;
        tb_cfg.taskbar_width = 400;
        tb_cfg.taskbar_offset = 25;
        let eff = tb_cfg.effective_for_bounds(display, work_area);
        assert_eq!(eff.window_height, 48);
        assert_eq!(eff.window_width, 400);
        assert!(eff.locked);
        assert!(eff.always_on_top);
        assert_eq!(eff.display_mode, DesktopLyricsDisplayMode::Single);

        // All 5 palettes resolve distinct active/inactive pairs.
        for (p, expected_active) in [
            (DesktopLyricsPalette::Accent, "#7aa2ff"),
            (DesktopLyricsPalette::Sunset, "#f3a6a6"),
            (DesktopLyricsPalette::Twilight, "#9b8cff"),
            (DesktopLyricsPalette::Warm, "#fff1d6"),
            (DesktopLyricsPalette::Custom, "#112233"),
        ] {
            let mut s = defaults.clone();
            s.palette = p;
            s.custom_active_color = "#112233".into();
            let (act, _) = s.palette_colors();
            assert_eq!(act, expected_active);
        }
    }

    #[test]
    fn locking_clears_toolbar_hover_and_does_not_block_pause_hide() {
        let area = LogicalRect::new(0, 0, 1280, 720);
        let mut view = DesktopLyricsWindow::new(Default::default(), area, area, Default::default());
        view.set_hovering(true, Instant::now());
        let mut settings = view.settings.clone();
        settings.locked = true;
        settings.hide_when_paused = true;
        settings.pause_hide_delay_seconds = 2;
        view.update_settings(settings);
        let now = Instant::now();
        view.set_hovering(true, now);
        view.set_locked_hovering(true, now);
        view.tick_timers(now + Duration::from_millis(510), None);
        assert!(view.unlock_affordance_visible);
        assert!(!view.hovering && !view.toolbar_visible);
        view.tick_timers(now + Duration::from_secs(3), None);
        assert!(view.paused_hidden);
    }

    #[test]
    fn horizontal_overflow_follows_the_clock_and_keeps_the_sung_word_visible() {
        let line = DesktopLyricsLine {
            id: "1".into(),
            start_ms: Some(1000),
            end_ms: None,
            text: "下一站 Next stop, the lakeside terminal".into(),
            translation: None,
            romanization: None,
            words: vec![],
        };
        let progress = |pos| line_scroll_progress(&line, Some(9000), 30000., pos);
        assert_eq!(progress(1400.), 0.);
        assert_eq!(progress(8800.), 1.);
        assert_eq!(progress(5000.), 0.5); // seeking back
        assert_eq!(line_scroll_progress(&line, None, 9000., 5000.), 0.5);
        assert_eq!(horizontal_scroll(1100., 500., progress(5000.), None), 300.);
        assert_eq!(horizontal_scroll(1100., 500., 0., Some(90.)), 0.);
        assert_eq!(horizontal_scroll(1100., 500., 0., Some(720.)), 470.);
        assert_eq!(horizontal_scroll(1100., 500., 0., Some(1080.)), 600.);
        let fitted = 600. * desktop_lyrics_fit_scale(600., 500.);
        assert_eq!(horizontal_scroll(fitted, 500., 1., None), 0.);
    }

    #[test]
    fn desktop_lyrics_timers_locked_hit_test_and_karaoke_slots() {
        let display = LogicalRect::new(0, 0, 1920, 1080);
        let work_area = LogicalRect::new(0, 0, 1920, 1040);
        let mut settings = DesktopLyricsSettingsV3::default();
        settings.hide_when_paused = true;
        settings.pause_hide_delay_seconds = 6;
        let mut win = DesktopLyricsWindow::new(
            settings,
            display,
            work_area,
            DesktopLyricsCallbacks::default(),
        );

        let t0 = Instant::now();
        win.set_hovering(true, t0);
        win.tick_timers(t0 + Duration::from_millis(400), None);
        assert!(!win.toolbar_visible);
        win.tick_timers(t0 + Duration::from_millis(550), None);
        assert!(win.toolbar_visible);

        // Unhovering while paused arms the 6s hideWhenPaused timer.
        win.set_hovering(false, t0 + Duration::from_millis(600));
        assert!(!win.paused_hidden);
        win.tick_timers(t0 + Duration::from_millis(6_601), None);
        assert!(win.paused_hidden);

        // Locking activates 500ms unlock affordance and 30x30px hit test.
        let mut locked = win.settings.clone();
        locked.locked = true;
        win.update_settings(locked);
        let tl = t0 + Duration::from_secs(7);
        win.set_locked_hovering(true, tl);
        win.tick_timers(tl + Duration::from_millis(550), Some((10, 10)));
        assert!(win.unlock_affordance_visible);
        assert!(!win.interaction_active);
        let rect = unlock_button_rect(960);
        assert_eq!(rect.width, 30);
        assert_eq!(rect.height, 30);
        assert!(rect.y + rect.height <= 38);
        let side = unlock_target(176, 610, DesktopLyricsWritingMode::Vertical);
        assert!(side.x + side.width <= 54);
        assert_eq!(side.y + side.height / 2, 305);
        win.tick_timers(
            tl + Duration::from_millis(600),
            Some((rect.x + 5, rect.y + 5)),
        );
        assert!(win.interaction_active);

        // Karaoke progress and alternating double-row slots match spec.
        let lines = vec![
            DesktopLyricsLine {
                id: "1".into(),
                start_ms: Some(1000),
                end_ms: Some(3000),
                text: "First line".into(),
                translation: None,
                romanization: None,
                words: vec![DesktopLyricsWord {
                    text: "First".into(),
                    start_ms: 1000,
                    end_ms: 2000,
                }],
            },
            DesktopLyricsLine {
                id: "2".into(),
                start_ms: Some(3000),
                end_ms: Some(5000),
                text: "Second line".into(),
                translation: None,
                romanization: None,
                words: vec![],
            },
        ];
        assert_eq!(find_active_lyric_index(&lines, 1500.0), 0);
        let slots = resolve_desktop_lyrics_slots(&lines, 0);
        assert!(slots[0].active);
        assert!(!slots[0].align_right);
        assert_eq!(slots[1].line.expect("line 2").id, "2");
        assert!(slots[1].align_right);
        assert!((word_karaoke_progress(&lines[0].words[0], 1500.0) - 0.5).abs() < 1e-6);
        assert!(build_line_karaoke_plan(&lines[0], 0, 36.0).is_some());

        // Drag state clears cleanly on mouse-up / mouse-up-out.
        win.dragging = true;
        assert!(win.finish_window_drag());
        assert!(!win.dragging);
        assert!(!win.finish_window_drag());

        assert_eq!(win.placeholder_label(UiLocale::ZhCn), Some("等待播放"));
        assert_eq!(
            win.placeholder_label(UiLocale::EnUs),
            Some("Waiting for playback")
        );
    }
}
