//! PlayerBar presentation modes, 14 rearrangeable controls, 160-band visualizer, auto-hide, and GPUI renderer.

use crate::metrics::{
    BREAKPOINT_NARROW_PLAYER_PX, BREAKPOINT_NAVIGATION_DRAWER_PX, BREAKPOINT_SHELL_COMPACT_PX,
    ShellCornerRadii, ShellRect,
};
use crate::view_model::{ShellAction, ShellActions, ShellInteractionState, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, Corners, FontWeight, Hsla, MouseButton, canvas, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use twilight_gpu_fx::{
    LiquidGlassSettings, LiquidGlassSurface, LiquidGlassSurfaceParams, MaterialTone,
};
use twilight_theme::ThemeMode;

/// Floating `standard` bar bottom distance from viewport bottom (`bottom: 14px`).
pub const STANDARD_PLAYER_BOTTOM_PX: f32 = 14.0;
/// Floating `standard` bar outer horizontal inset (`left: 18px; right: 18px`).
pub const STANDARD_PLAYER_SIDE_MARGIN_PX: f32 = 18.0;
/// Floating `standard` bar maximum centered width (`max-width: 1180px`).
pub const STANDARD_PLAYER_MAX_WIDTH_PX: f32 = 1180.0;
/// Floating `standard` bar corner radius (`border-radius: 20px`).
pub const STANDARD_PLAYER_RADIUS_PX: f32 = 20.0;
/// Standard play button base token (`--te-player-play-size: 44px`).
pub const STANDARD_PLAY_BUTTON_BASE_PX: f32 = 44.0;
/// Standard default utility control size (`--te-player-control-size: 32px`).
pub const STANDARD_CONTROL_SIZE_DEFAULT_PX: f32 = 32.0;
/// Attached-lyric tall control tier (`40px`, yielding `80.15px` total bar height).
pub const STANDARD_CONTROL_SIZE_ATTACHED_LYRIC_PX: f32 = 40.0;
/// Standard default bar height (`max(44*8/11, 32) + max(22, 11*1.65+4) + 18 = 72.15px`).
pub const STANDARD_PLAYER_HEIGHT_DEFAULT_PX: f32 = 72.15;
/// Standard attached-lyric bar height (`max(32, 40) + 22.15 + 18 = 80.15px`).
pub const STANDARD_PLAYER_HEIGHT_ATTACHED_LYRIC_PX: f32 = 80.15;

/// Mini floating control strip height (`40px`).
pub const MINI_PLAYER_HEIGHT_PX: f32 = 40.0;
/// Mini floating control strip corner radius (`16px`).
pub const MINI_PLAYER_RADIUS_PX: f32 = 16.0;
/// Mini floating control strip maximum width (`min(1120px, 100%)`).
pub const MINI_PLAYER_MAX_WIDTH_PX: f32 = 1120.0;
/// Mini strip margin subtracted inside shell (`width: calc(100% - 24px)`).
pub const MINI_PLAYER_WIDTH_INSET_PX: f32 = 24.0;

/// Compact bottom-attached strip base height without visualizer stage (`72px`).
pub const COMPACT_PLAYER_HEIGHT_PX: f32 = 72.0;
/// Compact playing-page skyline visualizer stage height (`--te-compact-visualizer-height: 138px`).
pub const COMPACT_VISUALIZER_STAGE_HEIGHT_PX: f32 = 138.0;
/// Compact total height when visualizer stage is active on desktop (`216px = 138px + 78px`).
pub const COMPACT_PLAYER_VISUALIZER_DESKTOP_HEIGHT_PX: f32 = 216.0;
/// Compact total height when visualizer stage is active below `760px` (`174px`).
pub const COMPACT_PLAYER_VISUALIZER_NARROW_HEIGHT_PX: f32 = 174.0;
/// Compact top-edge progress hairline visible thickness (`2px`).
pub const COMPACT_PROGRESS_LINE_HEIGHT_PX: f32 = 2.0;
/// Compact top-edge progress seek hit band height (`9px`).
pub const COMPACT_PROGRESS_HIT_HEIGHT_PX: f32 = 9.0;

/// Compact skyline visualizer band count (`COMPACT_VISUALIZER_BAND_COUNT = 160`).
pub const COMPACT_VISUALIZER_BAND_COUNT: usize = 160;

/// Auto-hide pointer bottom trigger default threshold (`120px`).
pub const AUTO_HIDE_REVEAL_THRESHOLD_DEFAULT_PX: f32 = 120.0;
pub const AUTO_HIDE_REVEAL_THRESHOLD_MIN_PX: f32 = 24.0;
pub const AUTO_HIDE_REVEAL_THRESHOLD_MAX_PX: f32 = 400.0;
/// Auto-hide delay after leaving trigger zone (`900ms`).
pub const AUTO_HIDE_DELAY_DEFAULT_MS: u32 = 900;
pub const AUTO_HIDE_DELAY_MAX_MS: u32 = 5000;

/// Player bar presentation shape (`src/shared/playerBar.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlayerBarMode {
    #[default]
    Standard,
    Mini,
    Compact,
}

/// Player bar visibility behavior (`src/shared/playerBar.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlayerBarVisibility {
    #[default]
    Visible,
    AutoHide,
    Hidden,
}

/// Resolved presentation pair narrowing `autoHide` to shapes with self-contained progress rails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerBarPresentation {
    pub mode: PlayerBarMode,
    pub auto_hide: bool,
    pub hidden: bool,
}

/// Resolves active mode and narrowed visibility (`resolvePlayerBarPresentation` in `shared/playerBar.ts`).
pub fn resolve_player_bar_presentation(
    global_mode: PlayerBarMode,
    playing_page_mode: Option<PlayerBarMode>,
    global_visibility: PlayerBarVisibility,
    playing_page_visibility: Option<PlayerBarVisibility>,
    on_playing_page: bool,
) -> PlayerBarPresentation {
    let mode = if on_playing_page {
        playing_page_mode.unwrap_or(global_mode)
    } else {
        global_mode
    };
    let visibility = if on_playing_page {
        playing_page_visibility.unwrap_or(global_visibility)
    } else {
        global_visibility
    };
    let hidden = visibility == PlayerBarVisibility::Hidden;
    let auto_hide =
        !hidden && visibility == PlayerBarVisibility::AutoHide && mode != PlayerBarMode::Standard;
    PlayerBarPresentation {
        mode,
        auto_hide,
        hidden,
    }
}

/// All 14 rearrangeable controls assignable across left/center/right player bar regions (`src/shared/playerBarLayout.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerBarControlId {
    Cover,
    TrackInfo,
    Transport,
    PlayPause,
    Time,
    Favorite,
    PlayMode,
    Volume,
    Queue,
    Hifi,
    Equalizer,
    DesktopLyrics,
    MiniPlayer,
    ExitPlayingPage,
}

/// Ordered canonical slice of all 14 `PlayerBarControlId` values.
pub const ALL_PLAYER_BAR_CONTROLS: &[PlayerBarControlId] = &[
    PlayerBarControlId::Cover,
    PlayerBarControlId::TrackInfo,
    PlayerBarControlId::Transport,
    PlayerBarControlId::PlayPause,
    PlayerBarControlId::Time,
    PlayerBarControlId::Favorite,
    PlayerBarControlId::PlayMode,
    PlayerBarControlId::Volume,
    PlayerBarControlId::Queue,
    PlayerBarControlId::Hifi,
    PlayerBarControlId::Equalizer,
    PlayerBarControlId::DesktopLyrics,
    PlayerBarControlId::MiniPlayer,
    PlayerBarControlId::ExitPlayingPage,
];

/// Region slot inside any `PlayerBar` shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerBarRegionName {
    Left,
    Center,
    Right,
}

/// Ordered control placement across the three regions of a shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerBarRegions {
    pub left: Vec<PlayerBarControlId>,
    pub center: Vec<PlayerBarControlId>,
    pub right: Vec<PlayerBarControlId>,
}

/// Per-shape customizable player bar layout contract (`DEFAULT_PLAYER_BAR_LAYOUT`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerBarLayoutSettings {
    pub standard: PlayerBarRegions,
    pub mini: PlayerBarRegions,
    pub compact: PlayerBarRegions,
}

impl Default for PlayerBarLayoutSettings {
    fn default() -> Self {
        Self {
            standard: PlayerBarRegions {
                left: vec![PlayerBarControlId::Cover, PlayerBarControlId::TrackInfo],
                center: vec![PlayerBarControlId::Transport],
                right: vec![
                    PlayerBarControlId::Favorite,
                    PlayerBarControlId::PlayMode,
                    PlayerBarControlId::Volume,
                    PlayerBarControlId::Queue,
                    PlayerBarControlId::MiniPlayer,
                    PlayerBarControlId::DesktopLyrics,
                    PlayerBarControlId::Hifi,
                ],
            },
            mini: PlayerBarRegions {
                left: vec![PlayerBarControlId::PlayPause],
                center: Vec::new(),
                right: vec![
                    PlayerBarControlId::PlayMode,
                    PlayerBarControlId::Volume,
                    PlayerBarControlId::Queue,
                    PlayerBarControlId::Hifi,
                    PlayerBarControlId::ExitPlayingPage,
                ],
            },
            compact: PlayerBarRegions {
                left: vec![
                    PlayerBarControlId::Cover,
                    PlayerBarControlId::TrackInfo,
                    PlayerBarControlId::Favorite,
                    PlayerBarControlId::MiniPlayer,
                ],
                center: vec![
                    PlayerBarControlId::PlayMode,
                    PlayerBarControlId::Transport,
                    PlayerBarControlId::Equalizer,
                ],
                right: vec![
                    PlayerBarControlId::Time,
                    PlayerBarControlId::Hifi,
                    PlayerBarControlId::Volume,
                    PlayerBarControlId::DesktopLyrics,
                    PlayerBarControlId::Queue,
                    PlayerBarControlId::ExitPlayingPage,
                ],
            },
        }
    }
}

impl PlayerBarLayoutSettings {
    /// Returns the regions for a resolved `PlayerBarMode`.
    pub fn regions_for(&self, mode: PlayerBarMode) -> &PlayerBarRegions {
        match mode {
            PlayerBarMode::Standard => &self.standard,
            PlayerBarMode::Mini => &self.mini,
            PlayerBarMode::Compact => &self.compact,
        }
    }
}

fn default_play_control_placement(
    mode: PlayerBarMode,
) -> (PlayerBarRegionName, PlayerBarControlId) {
    let defaults = PlayerBarLayoutSettings::default();
    let r = defaults.regions_for(mode);
    for (region_name, items) in [
        (PlayerBarRegionName::Left, &r.left),
        (PlayerBarRegionName::Center, &r.center),
        (PlayerBarRegionName::Right, &r.right),
    ] {
        for &id in items {
            if matches!(
                id,
                PlayerBarControlId::Transport | PlayerBarControlId::PlayPause
            ) {
                return (region_name, id);
            }
        }
    }
    (PlayerBarRegionName::Center, PlayerBarControlId::Transport)
}

/// Normalizes a region arrangement (`normalizeRegions`): deduplicates controls across regions,
/// preserves explicit empty slices, and restores a playable control (`Transport`/`PlayPause`) if removed.
pub fn normalize_player_bar_regions(
    raw_left: Option<&[PlayerBarControlId]>,
    raw_center: Option<&[PlayerBarControlId]>,
    raw_right: Option<&[PlayerBarControlId]>,
    mode: PlayerBarMode,
) -> PlayerBarRegions {
    let defaults = PlayerBarLayoutSettings::default();
    let fallback = defaults.regions_for(mode);
    let mut placed = HashSet::new();
    let mut out = PlayerBarRegions {
        left: Vec::new(),
        center: Vec::new(),
        right: Vec::new(),
    };

    for (src, fb, dst) in [
        (raw_left, &fallback.left, &mut out.left),
        (raw_center, &fallback.center, &mut out.center),
        (raw_right, &fallback.right, &mut out.right),
    ] {
        let items = src.unwrap_or(fb.as_slice());
        for &id in items {
            if placed.insert(id) {
                dst.push(id);
            }
        }
    }

    let has_play_control = placed.contains(&PlayerBarControlId::Transport)
        || placed.contains(&PlayerBarControlId::PlayPause);
    if !has_play_control {
        let (region, control) = default_play_control_placement(mode);
        match region {
            PlayerBarRegionName::Left => out.left.push(control),
            PlayerBarRegionName::Center => out.center.push(control),
            PlayerBarRegionName::Right => out.right.push(control),
        }
    }
    out
}

/// Returns controls not currently placed in any of the three regions.
pub fn unplaced_player_bar_controls(regions: &PlayerBarRegions) -> Vec<PlayerBarControlId> {
    let placed: HashSet<PlayerBarControlId> = regions
        .left
        .iter()
        .chain(regions.center.iter())
        .chain(regions.right.iter())
        .copied()
        .collect();
    ALL_PLAYER_BAR_CONTROLS
        .iter()
        .copied()
        .filter(|id| !placed.contains(id))
        .collect()
}

/// Computes exact `--te-standard-bar-height` matching `PlayerBar.css:222-232`.
/// At `body_font_px = 14.0`, `control_size_px = 32.0` -> `72.15px`.
/// With attached lyric taller control row `control_size_px = 40.0` -> `80.15px`.
pub fn compute_standard_bar_height_px(
    body_font_px: f32,
    play_size_px: f32,
    control_size_px: f32,
) -> f32 {
    let play_height = play_size_px * (8.0 / 11.0);
    let label_height = body_font_px * (11.0 / 14.0) * 1.65;
    let progress_row_height = 22.0f32.max(label_height + 4.0);
    play_height.max(control_size_px) + progress_row_height + 18.0
}

/// Resolved `PlayerBar` rectangle, padding, and radii for the current window and mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlayerBarGeometry {
    pub presentation: PlayerBarPresentation,
    pub bounds: ShellRect,
    pub corner_radii: ShellCornerRadii,
    pub padding_x_px: f32,
    pub column_gap_px: f32,
    pub visualizer_stage_height_px: f32,
    pub cover_size_px: f32,
    pub cover_radius_px: f32,
    pub bottom_clearance_px: f32,
    pub hidden_translate_y_px: f32,
}

/// Resolves exact pixel coordinates and column metrics for `Standard`, `Mini`, and `Compact` bars.
pub fn resolve_player_bar_geometry(model: &ShellViewModel) -> PlayerBarGeometry {
    let vw = model.window.width.max(1.0);
    let vh = model.window.height.max(1.0);
    let presentation = resolve_player_bar_presentation(
        model.player_bar_mode,
        model.playing_page_mode,
        model.player_bar_visibility,
        model.playing_page_visibility,
        model.window.immersive,
    );

    if presentation.hidden || !model.window.has_player_bar {
        return PlayerBarGeometry {
            presentation,
            bounds: ShellRect::new(0.0, vh, vw, 0.0),
            corner_radii: ShellCornerRadii::zero(),
            padding_x_px: 0.0,
            column_gap_px: 0.0,
            visualizer_stage_height_px: 0.0,
            cover_size_px: 0.0,
            cover_radius_px: 0.0,
            bottom_clearance_px: 0.0,
            hidden_translate_y_px: 96.0,
        };
    }

    match presentation.mode {
        PlayerBarMode::Standard => {
            let control_size = if model.playback.attached_lyric_mode {
                STANDARD_CONTROL_SIZE_ATTACHED_LYRIC_PX
            } else {
                STANDARD_CONTROL_SIZE_DEFAULT_PX
            };
            let height =
                compute_standard_bar_height_px(14.0, STANDARD_PLAY_BUTTON_BASE_PX, control_size);
            let shell_avail = (vw - STANDARD_PLAYER_SIDE_MARGIN_PX * 2.0).max(0.0);
            let bar_width = shell_avail.min(STANDARD_PLAYER_MAX_WIDTH_PX);
            let x = ((vw - bar_width) * 0.5).max(STANDARD_PLAYER_SIDE_MARGIN_PX);
            let y = (vh - STANDARD_PLAYER_BOTTOM_PX - height).max(0.0);
            let padding_x = if vw <= BREAKPOINT_NAVIGATION_DRAWER_PX {
                14.0
            } else {
                10.0
            };
            let column_gap = if vw <= BREAKPOINT_NARROW_PLAYER_PX {
                8.0
            } else if vw <= BREAKPOINT_NAVIGATION_DRAWER_PX {
                12.0
            } else {
                22.0
            };
            PlayerBarGeometry {
                presentation,
                bounds: ShellRect::new(x, y, bar_width, height),
                corner_radii: ShellCornerRadii::all(STANDARD_PLAYER_RADIUS_PX),
                padding_x_px: padding_x,
                column_gap_px: column_gap,
                visualizer_stage_height_px: 0.0,
                cover_size_px: (height - 20.0).max(0.0),
                cover_radius_px: 10.0,
                bottom_clearance_px: (vh - y + 8.0).ceil(),
                hidden_translate_y_px: height + 24.0,
            }
        }
        PlayerBarMode::Mini => {
            let height = MINI_PLAYER_HEIGHT_PX;
            let shell_avail = (vw - STANDARD_PLAYER_SIDE_MARGIN_PX * 2.0).max(0.0);
            let inner_avail = (shell_avail - MINI_PLAYER_WIDTH_INSET_PX).max(0.0);
            let bar_width = inner_avail.min(MINI_PLAYER_MAX_WIDTH_PX);
            let x = ((vw - bar_width) * 0.5).max(0.0);
            let y = (vh - STANDARD_PLAYER_BOTTOM_PX - height).max(0.0);
            let hidden_tucked = presentation.auto_hide && !model.auto_hide_revealed;
            PlayerBarGeometry {
                presentation,
                bounds: ShellRect::new(x, y, bar_width, height),
                corner_radii: ShellCornerRadii::all(MINI_PLAYER_RADIUS_PX),
                padding_x_px: 10.0,
                column_gap_px: 10.0,
                visualizer_stage_height_px: 0.0,
                cover_size_px: 28.0,
                cover_radius_px: 7.0,
                bottom_clearance_px: if hidden_tucked {
                    0.0
                } else {
                    (vh - y + 8.0).ceil()
                },
                hidden_translate_y_px: height + 24.0,
            }
        }
        PlayerBarMode::Compact => {
            let visualizer_active = model.window.immersive && model.compact_visualizer_enabled;
            let height = if visualizer_active {
                if vw <= BREAKPOINT_SHELL_COMPACT_PX {
                    COMPACT_PLAYER_VISUALIZER_NARROW_HEIGHT_PX
                } else {
                    COMPACT_PLAYER_VISUALIZER_DESKTOP_HEIGHT_PX
                }
            } else {
                COMPACT_PLAYER_HEIGHT_PX
            };
            let stage_height = if visualizer_active {
                COMPACT_VISUALIZER_STAGE_HEIGHT_PX
            } else {
                0.0
            };
            let y = (vh - height).max(0.0);
            let hidden_tucked = presentation.auto_hide && !model.auto_hide_revealed;
            PlayerBarGeometry {
                presentation,
                bounds: ShellRect::new(0.0, y, vw, height),
                corner_radii: ShellCornerRadii::zero(),
                padding_x_px: 18.0,
                column_gap_px: 16.0,
                visualizer_stage_height_px: stage_height,
                cover_size_px: 46.0,
                cover_radius_px: 12.0,
                bottom_clearance_px: if hidden_tucked {
                    if visualizer_active { stage_height } else { 0.0 }
                } else {
                    height
                },
                hidden_translate_y_px: if visualizer_active {
                    (height - stage_height).max(0.0)
                } else {
                    height + 24.0
                },
            }
        }
    }
}

/// Pure reveal threshold predicate (`shouldRevealForPointer` in `usePlaybarAutoHide.ts`).
pub fn should_reveal_for_pointer(pointer_y: f32, viewport_height: f32, threshold_px: f32) -> bool {
    if !pointer_y.is_finite()
        || !viewport_height.is_finite()
        || !threshold_px.is_finite()
        || threshold_px < 0.0
    {
        return false;
    }
    viewport_height - pointer_y <= threshold_px
}

/// State machine coordinating auto-hide reveal zone (`120px`), `keepOpen`, focus/hover locks, and `900ms` delay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoHideController {
    pub active: bool,
    pub reveal_threshold_px: f32,
    pub hide_delay_ms: u32,
    pub revealed: bool,
    pub keep_open: bool,
    pub pointer_near_bottom: bool,
    pub pointer_inside: bool,
    pub focus_inside: bool,
    pub pending_hide_elapsed_ms: Option<u32>,
}

impl Default for AutoHideController {
    fn default() -> Self {
        Self {
            active: false,
            reveal_threshold_px: AUTO_HIDE_REVEAL_THRESHOLD_DEFAULT_PX,
            hide_delay_ms: AUTO_HIDE_DELAY_DEFAULT_MS,
            revealed: true,
            keep_open: false,
            pointer_near_bottom: false,
            pointer_inside: false,
            focus_inside: false,
            pending_hide_elapsed_ms: None,
        }
    }
}

impl AutoHideController {
    /// Creates an initialized controller clamping bounds cleanly.
    pub fn new(active: bool, reveal_threshold_px: f32, hide_delay_ms: u32) -> Self {
        let clamped_threshold = reveal_threshold_px.clamp(
            AUTO_HIDE_REVEAL_THRESHOLD_MIN_PX,
            AUTO_HIDE_REVEAL_THRESHOLD_MAX_PX,
        );
        let clamped_delay = hide_delay_ms.min(AUTO_HIDE_DELAY_MAX_MS);
        let mut ctrl = Self {
            active,
            reveal_threshold_px: clamped_threshold,
            hide_delay_ms: clamped_delay,
            revealed: true,
            ..Self::default()
        };
        if active {
            ctrl.schedule_hide();
        }
        ctrl
    }

    /// True if any drawer/pointer/focus engagement prevents hiding.
    pub fn holds_open(&self) -> bool {
        self.keep_open || self.pointer_near_bottom || self.pointer_inside || self.focus_inside
    }

    pub fn reveal(&mut self) {
        self.pending_hide_elapsed_ms = None;
        self.revealed = true;
    }

    pub fn schedule_hide(&mut self) {
        if !self.active || self.holds_open() || !self.revealed {
            return;
        }
        if self.hide_delay_ms == 0 {
            self.revealed = false;
            self.pending_hide_elapsed_ms = None;
        } else if self.pending_hide_elapsed_ms.is_none() {
            self.pending_hide_elapsed_ms = Some(0);
        }
    }

    /// Processes pointer Y coordinates and either reveals immediately or arms the `900ms` countdown.
    pub fn on_pointer_move(&mut self, pointer_y: f32, viewport_height: f32) {
        if !self.active {
            return;
        }
        self.pointer_near_bottom =
            should_reveal_for_pointer(pointer_y, viewport_height, self.reveal_threshold_px);
        if self.pointer_near_bottom {
            self.reveal();
        } else if self.revealed {
            self.schedule_hide();
        }
    }

    /// Updates drawer lock state (`keep_open`).
    pub fn set_keep_open(&mut self, keep_open: bool) {
        self.keep_open = keep_open;
        if self.active {
            if self.holds_open() {
                self.reveal();
            } else {
                self.schedule_hide();
            }
        }
    }

    /// Advances idle timer in milliseconds; transitions `revealed -> false` after `hide_delay_ms`.
    pub fn advance_time_ms(&mut self, delta_ms: u32) {
        if !self.active || self.holds_open() {
            self.pending_hide_elapsed_ms = None;
            return;
        }
        if let Some(elapsed) = self.pending_hide_elapsed_ms {
            let next = elapsed.saturating_add(delta_ms);
            if next >= self.hide_delay_ms {
                self.pending_hide_elapsed_ms = None;
                self.revealed = false;
            } else {
                self.pending_hide_elapsed_ms = Some(next);
            }
        }
    }
}

fn clamp_unit_f32(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Resamples linear FFT spectrum onto 160 low-frequency weighted skyline bands (`compactVisualizerBands`).
pub fn compact_visualizer_bands(spectrum: &[f32], band_count: usize) -> Vec<f32> {
    let count = band_count.max(2);
    if spectrum.is_empty() {
        return vec![0.0; count];
    }
    let last_idx = spectrum.len().saturating_sub(1);
    let mut sampled = Vec::with_capacity(count);
    let denom = (count - 1).max(1) as f32;
    for i in 0..count {
        let ratio = i as f32 / denom;
        let src_pos = ratio.powf(1.72) * (last_idx as f32);
        let left = (src_pos.floor() as usize).min(last_idx);
        let right = (left + 1).min(last_idx);
        let frac = src_pos - left as f32;
        let val =
            clamp_unit_f32(spectrum[left]) * (1.0 - frac) + clamp_unit_f32(spectrum[right]) * frac;
        sampled.push(clamp_unit_f32(val));
    }

    let peak = sampled.iter().copied().fold(0.0f32, f32::max);
    if peak < 0.002 {
        return sampled;
    }

    let adaptive_gain = (0.86 / peak.max(0.24)).min(2.2);
    (0..count)
        .map(|i| {
            let prev = sampled[i.saturating_sub(1)];
            let curr = sampled[i];
            let next = sampled[(i + 1).min(count - 1)];
            let softened = prev * 0.16 + curr * 0.68 + next * 0.16;
            let gated = (softened - 0.025).max(0.0) * adaptive_gain;
            clamp_unit_f32(gated.powf(1.42))
        })
        .collect()
}

/// Extracts transient envelope from raw PCM waveform (`compactWaveformBands`).
pub fn compact_waveform_bands(waveform: &[f32], band_count: usize) -> Vec<f32> {
    let count = band_count.max(2);
    if waveform.is_empty() {
        return vec![0.0; count];
    }
    let finite: Vec<f32> = waveform
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .collect();
    let center = finite.iter().sum::<f32>() / finite.len() as f32;
    let len = finite.len();
    let last_idx = len.saturating_sub(1);

    let mut envelope = Vec::with_capacity(count);
    for i in 0..count {
        let start = (i * len) / count;
        let end = (((i + 1) * len) / count).max(start + 1).min(len);
        let peak = finite[start..end]
            .iter()
            .map(|&v| clamp_unit_f32((v - center).abs()))
            .fold(0.0f32, f32::max);

        let src_pos = ((i as f32 + 0.5) / count as f32) * last_idx as f32;
        let left = (src_pos.floor() as usize).min(last_idx);
        let right = (left + 1).min(last_idx);
        let frac = src_pos - left as f32;
        let interp = finite[left] * (1.0 - frac) + finite[right] * frac;
        let representative = clamp_unit_f32((interp - center).abs());
        envelope.push(representative * 0.84 + peak * 0.16);
    }

    let peak = envelope.iter().copied().fold(0.0f32, f32::max);
    let floor = envelope.iter().copied().fold(f32::INFINITY, f32::min);
    let range = peak - floor;
    if peak < 0.002 || range < 0.0005 {
        return envelope;
    }

    (0..count)
        .map(|i| {
            let prev = envelope[i.saturating_sub(1)];
            let curr = envelope[i];
            let next = envelope[(i + 1).min(count - 1)];
            let softened = prev * 0.05 + curr * 0.90 + next * 0.05;
            clamp_unit_f32((softened - floor) / range)
        })
        .collect()
}

/// Blends spectral FFT curves with transient waveform detail (`compactSkylineBands`).
pub fn compact_skyline_bands(spectrum: &[f32], waveform: &[f32], band_count: usize) -> Vec<f32> {
    let spectral = compact_visualizer_bands(spectrum, band_count);
    let transients = compact_waveform_bands(waveform, band_count);
    let finite: Vec<f32> = waveform
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .collect();
    let center = if finite.is_empty() {
        0.0
    } else {
        finite.iter().sum::<f32>() / finite.len() as f32
    };
    let waveform_peak = clamp_unit_f32(
        finite
            .iter()
            .map(|&v| (v - center).abs())
            .fold(0.0f32, f32::max),
    );

    spectral
        .iter()
        .enumerate()
        .map(|(i, &val)| {
            let transient =
                transients.get(i).copied().unwrap_or(0.0).powf(2.4) * waveform_peak * 0.16;
            clamp_unit_f32(val.max(val * 0.9 + transient))
        })
        .collect()
}

fn bar_palette(model: &ShellViewModel) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let bg = if model.player_bar_mode == PlayerBarMode::Compact {
        if model.window.immersive && model.compact_visualizer_enabled {
            rgba(0x00000000).into()
        } else if dark {
            rgb(0x101216).into()
        } else {
            rgb(0xf5f5f7).into()
        }
    } else if model.liquid_glass_chrome {
        if dark {
            rgba(0x101113b8).into()
        } else {
            rgba(0xf8fafce0).into()
        }
    } else if dark {
        rgb(0x181b20).into()
    } else {
        rgb(0xfafafa).into()
    };
    let ink: Hsla = if dark {
        rgb(0xf4f7fb).into()
    } else {
        rgb(0x111827).into()
    };
    let muted: Hsla = if dark {
        rgb(0x9aa3b2).into()
    } else {
        rgb(0x64748b).into()
    };
    let accent: Hsla = if dark {
        rgb(0xa885f7).into()
    } else {
        rgb(0x7c4dff).into()
    };
    let surface_chip: Hsla = if dark {
        rgba(0xffffff16).into()
    } else {
        rgba(0x0f172a12).into()
    };
    (bg, ink, muted, accent, surface_chip)
}

fn format_mm_ss(sec: f64) -> String {
    if !sec.is_finite() || sec <= 0.0 {
        return "0:00".to_string();
    }
    let total = sec.floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

fn control_short_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    active: bool,
    ink: Hsla,
    accent: Hsla,
    hover_bg: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(30.0))
        .h(px(30.0))
        .px(px(6.0))
        .rounded(px(9.0))
        .cursor_pointer()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active { accent } else { ink })
        .bg(if active {
            accent.opacity(0.14)
        } else {
            rgba(0x00000000).into()
        })
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
            actions.dispatch(&action);
        })
        .child(label.to_string())
        .into_any_element()
}

fn render_player_control(
    control: PlayerBarControlId,
    geometry: &PlayerBarGeometry,
    model: &ShellViewModel,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    chip_bg: Hsla,
    actions: &ShellActions,
) -> Option<AnyElement> {
    let pb = &model.playback;
    match control {
        PlayerBarControlId::Cover => {
            let act = actions.clone();
            Some(
                div()
                    .id("pb-cover")
                    .w(px(geometry.cover_size_px))
                    .h(px(geometry.cover_size_px))
                    .rounded(px(geometry.cover_radius_px))
                    .bg(chip_bg)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(ink)
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act.dispatch(&ShellAction::OpenPlayingPage);
                    })
                    .child("IMG")
                    .into_any_element(),
            )
        }
        PlayerBarControlId::TrackInfo => {
            let subtitle = if pb.is_live {
                format!("LIVE - {}", pb.artist)
            } else if pb.is_buffering {
                format!("Buffering - {}", pb.artist)
            } else {
                pb.artist.clone()
            };
            Some(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(pb.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(subtitle),
                    )
                    .into_any_element(),
            )
        }
        PlayerBarControlId::Transport => {
            let prev = control_short_button(
                "pb-prev",
                "<<",
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::PreviousTrack,
                actions.clone(),
            );
            let act_play = actions.clone();
            let play = div()
                .id("pb-play-pause")
                .flex()
                .items_center()
                .justify_center()
                .w(px(34.0))
                .h(px(34.0))
                .rounded_full()
                .cursor_pointer()
                .bg(accent)
                .text_color(rgb(0xffffff))
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                    act_play.dispatch(&ShellAction::TogglePlayPause);
                })
                .child(if pb.is_playing { "||" } else { ">" });
            let next = control_short_button(
                "pb-next",
                ">>",
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::NextTrack,
                actions.clone(),
            );
            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(prev)
                    .child(play)
                    .child(next)
                    .into_any_element(),
            )
        }
        PlayerBarControlId::PlayPause => Some(control_short_button(
            "pb-single-play",
            if pb.is_playing { "||" } else { ">" },
            pb.is_playing,
            ink,
            accent,
            chip_bg,
            ShellAction::TogglePlayPause,
            actions.clone(),
        )),
        PlayerBarControlId::Time => {
            let text = if pb.is_live {
                "LIVE".to_string()
            } else {
                format!(
                    "{} / {}",
                    format_mm_ss(pb.position_sec),
                    format_mm_ss(pb.duration_sec)
                )
            };
            Some(
                div()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(text)
                    .into_any_element(),
            )
        }
        PlayerBarControlId::Favorite => {
            if !pb.favorite_supported {
                return None;
            }
            Some(control_short_button(
                "pb-fav",
                "<3",
                pb.is_favorite,
                ink,
                rgb(0xe84393).into(),
                chip_bg,
                ShellAction::ToggleFavorite,
                actions.clone(),
            ))
        }
        PlayerBarControlId::PlayMode => Some(control_short_button(
            "pb-mode",
            pb.play_mode.label(),
            false,
            ink,
            accent,
            chip_bg,
            ShellAction::CyclePlayMode,
            actions.clone(),
        )),
        PlayerBarControlId::Volume => Some(control_short_button(
            "pb-volume",
            if pb.muted { "Mute" } else { "Vol" },
            model.volume_drawer_open,
            ink,
            accent,
            chip_bg,
            ShellAction::ToggleVolumeDrawer,
            actions.clone(),
        )),
        PlayerBarControlId::Queue => Some(control_short_button(
            "pb-queue",
            "Queue",
            model.queue.open,
            ink,
            accent,
            chip_bg,
            ShellAction::ToggleQueueDrawer,
            actions.clone(),
        )),
        PlayerBarControlId::Hifi => Some(control_short_button(
            "pb-hifi",
            "HiFi",
            model.hifi.open,
            ink,
            accent,
            chip_bg,
            ShellAction::ToggleHifiPanel,
            actions.clone(),
        )),
        PlayerBarControlId::Equalizer => Some(control_short_button(
            "pb-eq",
            "EQ",
            false,
            ink,
            accent,
            chip_bg,
            ShellAction::OpenEqualizer,
            actions.clone(),
        )),
        PlayerBarControlId::DesktopLyrics => Some(control_short_button(
            "pb-dlyrics",
            "LRC",
            pb.desktop_lyrics_on,
            ink,
            accent,
            chip_bg,
            ShellAction::ToggleDesktopLyrics,
            actions.clone(),
        )),
        PlayerBarControlId::MiniPlayer => Some(control_short_button(
            "pb-mini",
            "Mini",
            false,
            ink,
            accent,
            chip_bg,
            ShellAction::OpenMiniPlayer,
            actions.clone(),
        )),
        PlayerBarControlId::ExitPlayingPage => {
            if !model.window.immersive {
                return None;
            }
            Some(control_short_button(
                "pb-exit-playing",
                "Back",
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::ExitPlayingPage,
                actions.clone(),
            ))
        }
    }
}

/// Builds a GPUI canvas layer that renders `twilight_gpu_fx::LiquidGlassSurface` across the capsule bounds.
fn render_liquid_glass_backdrop(
    model: &ShellViewModel,
    radii: ShellCornerRadii,
    cached_surface: Option<Arc<LiquidGlassSurface>>,
) -> AnyElement {
    let tone = if model.theme_mode == ThemeMode::Dark || model.window.immersive {
        MaterialTone::Dark
    } else {
        MaterialTone::Light
    };
    let surface = cached_surface.unwrap_or_else(|| {
        Arc::new(LiquidGlassSurface::new(LiquidGlassSurfaceParams {
            settings: LiquidGlassSettings::default(),
            app_tone: tone,
            ..LiquidGlassSurfaceParams::default()
        }))
    });
    let corners: Corners<gpui::Pixels> = radii.to_gpui();

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, _prepaint, window, _cx| {
            window.paint_custom_surface(bounds, corners, surface);
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn render_interactive_seek_rail(
    id: &'static str,
    full_width: bool,
    visual_height_px: f32,
    hit_height_px: f32,
    rounded: bool,
    progress_ratio: f32,
    track_bg: Hsla,
    accent: Hsla,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    let bounds_paint = interaction.progress_track_bounds.clone();
    let bounds_down = interaction.progress_track_bounds.clone();
    let drag_down = interaction.progress_dragging.clone();
    let act_down = actions.clone();

    let mut fill = div().h_full().w(gpui::relative(progress_ratio)).bg(accent);
    if rounded {
        fill = fill.rounded_full();
    }

    let mut track = div()
        .w_full()
        .h(px(visual_height_px))
        .bg(track_bg)
        .overflow_hidden()
        .child(fill);
    if rounded {
        track = track.rounded_full();
    }

    let mut wrap = div()
        .id(id)
        .relative()
        .flex()
        .h(px(hit_height_px))
        .cursor_pointer();
    if rounded {
        wrap = wrap.items_center();
    } else {
        wrap = wrap.items_start();
    }
    if full_width {
        wrap = wrap.w_full().flex_shrink_0();
    } else {
        wrap = wrap.flex_1();
    }

    wrap.child(
        canvas(
            move |bounds, _w, _cx| {
                *bounds_paint.lock().unwrap_or_else(|e| e.into_inner()) = Some(bounds);
            },
            |_bounds, _p, _w, _cx| {},
        )
        .absolute()
        .inset_0(),
    )
    .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
        cx.stop_propagation();
        *drag_down.lock().unwrap_or_else(|e| e.into_inner()) = true;
        if let Some(b) = *bounds_down.lock().unwrap_or_else(|e| e.into_inner()) {
            let width = b.size.width.as_f32().max(1.0);
            let ratio = ((ev.position.x.as_f32() - b.origin.x.as_f32()) / width).clamp(0.0, 1.0);
            act_down.dispatch(&ShellAction::SeekRatio(ratio));
        }
    })
    .child(track)
    .into_any_element()
}

/// Renders `PlayerBar` in `Standard`, `Compact`, or `Mini` shapes with Liquid Glass and skyline stage.
pub fn render_player_bar(
    model: &ShellViewModel,
    geometry: &PlayerBarGeometry,
    liquid_surface: Option<Arc<LiquidGlassSurface>>,
    actions: &ShellActions,
) -> AnyElement {
    render_player_bar_interactive(
        model,
        geometry,
        liquid_surface,
        actions,
        &ShellInteractionState::default(),
    )
}

/// Renders `PlayerBar` wired with persistent seek track bounds & drag state.
pub fn render_player_bar_interactive(
    model: &ShellViewModel,
    geometry: &PlayerBarGeometry,
    liquid_surface: Option<Arc<LiquidGlassSurface>>,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    if geometry.presentation.hidden || !model.window.has_player_bar {
        return div().w(px(0.0)).h(px(0.0)).into_any_element();
    }

    let regions = normalize_player_bar_regions(
        Some(
            &model
                .player_bar_layout
                .regions_for(geometry.presentation.mode)
                .left,
        ),
        Some(
            &model
                .player_bar_layout
                .regions_for(geometry.presentation.mode)
                .center,
        ),
        Some(
            &model
                .player_bar_layout
                .regions_for(geometry.presentation.mode)
                .right,
        ),
        geometry.presentation.mode,
    );
    let (bg, ink, muted, accent, chip_bg) = bar_palette(model);

    let mut left_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .min_w(px(0.0));
    for &c in &regions.left {
        if let Some(el) =
            render_player_control(c, geometry, model, ink, muted, accent, chip_bg, actions)
        {
            left_row = left_row.child(el);
        }
    }

    let mut center_col = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(4.0));
    let mut center_btns = div().flex().flex_row().items_center().gap(px(8.0));
    for &c in &regions.center {
        if let Some(el) =
            render_player_control(c, geometry, model, ink, muted, accent, chip_bg, actions)
        {
            center_btns = center_btns.child(el);
        }
    }
    center_col = center_col.child(center_btns);

    let progress_ratio = if model.playback.duration_sec > 0.0 {
        (model.playback.position_sec / model.playback.duration_sec).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    if geometry.presentation.mode == PlayerBarMode::Standard {
        let mut bar_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .max_w(px(460.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(format_mm_ss(model.playback.position_sec)),
            )
            .child(render_interactive_seek_rail(
                "pb-standard-seek",
                false,
                5.0,
                18.0,
                true,
                progress_ratio,
                chip_bg,
                accent,
                actions,
                interaction,
            ))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(format_mm_ss(model.playback.duration_sec)),
            );
        if model.playback.attached_lyric_mode {
            if let Some(line) = &model.playback.attached_lyric_line {
                bar_row = bar_row.child(
                    div()
                        .ml(px(8.0))
                        .text_size(px(11.0))
                        .text_color(ink.opacity(0.85))
                        .child(line.clone()),
                );
            }
        }
        center_col = center_col.child(bar_row);
    } else if geometry.presentation.mode == PlayerBarMode::Mini {
        center_col = center_col.child(render_interactive_seek_rail(
            "pb-mini-seek",
            true,
            4.0,
            16.0,
            true,
            progress_ratio,
            chip_bg,
            accent,
            actions,
            interaction,
        ));
    }

    let mut right_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .min_w(px(0.0));
    for &c in &regions.right {
        if let Some(el) =
            render_player_control(c, geometry, model, ink, muted, accent, chip_bg, actions)
        {
            right_row = right_row.child(el);
        }
    }

    let mut bar = div()
        .id("player-bar")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(geometry.bounds.width))
        .h(px(geometry.bounds.height))
        .bg(bg);

    bar.style().corner_radii = geometry.corner_radii.to_gpui_refinement();

    if geometry.presentation.mode == PlayerBarMode::Standard && model.liquid_glass_chrome {
        bar = bar.child(render_liquid_glass_backdrop(
            model,
            geometry.corner_radii,
            liquid_surface,
        ));
    }

    if geometry.presentation.mode == PlayerBarMode::Compact
        && geometry.visualizer_stage_height_px > 0.0
    {
        let bands = compact_skyline_bands(
            if model.playback.is_playing {
                &model.playback.spectrum
            } else {
                &[]
            },
            if model.playback.is_playing {
                &model.playback.waveform
            } else {
                &[]
            },
            COMPACT_VISUALIZER_BAND_COUNT,
        );
        let mut skyline = div()
            .flex()
            .flex_row()
            .items_end()
            .w_full()
            .h(px(geometry.visualizer_stage_height_px))
            .gap(px(1.0))
            .px(px(1.0))
            .pb(px(3.0));
        for level in bands {
            let h_px = (44.0 * level.max(0.07)).clamp(3.0, 44.0);
            skyline = skyline.child(div().flex_1().h(px(h_px)).rounded_full().bg(accent.opacity(
                if model.playback.is_playing {
                    0.68
                } else {
                    0.30
                },
            )));
        }
        bar = bar.child(skyline);
    }

    bar = bar.child(
        div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .px(px(geometry.padding_x_px))
            .gap(px(geometry.column_gap_px))
            .child(left_row)
            .child(center_col)
            .child(right_row),
    );

    if geometry.presentation.mode == PlayerBarMode::Compact {
        bar = bar.child(
            div()
                .absolute()
                .top(px(geometry.visualizer_stage_height_px))
                .left_0()
                .right_0()
                .h(px(COMPACT_PROGRESS_HIT_HEIGHT_PX))
                .child(render_interactive_seek_rail(
                    "pb-compact-seek",
                    true,
                    COMPACT_PROGRESS_LINE_HEIGHT_PX,
                    COMPACT_PROGRESS_HIT_HEIGHT_PX,
                    false,
                    progress_ratio,
                    accent.opacity(0.22),
                    accent,
                    actions,
                    interaction,
                )),
        );
    }

    bar.into_any_element()
}
