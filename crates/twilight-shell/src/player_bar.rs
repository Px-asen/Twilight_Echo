//! PlayerBar presentation modes, 14 rearrangeable controls, 160-band visualizer, auto-hide, and GPUI renderer.

use crate::metrics::{
    BREAKPOINT_NAVIGATION_DRAWER_PX, BREAKPOINT_SHELL_COMPACT_PX, ShellCornerRadii, ShellRect,
};
use crate::shell_css::{self, PLAYER};
use crate::view_model::{
    PlayModeKind, ShellAction, ShellActions, ShellInteractionState, ShellViewModel,
};
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, Corners, FontWeight, Hsla, MouseButton, anchored, canvas, deferred, div,
    linear_color_stop, linear_gradient, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use twilight_gpu_fx::{
    LiquidGlassSurface, LiquidGlassSurfaceParams, LiquidGlassVariant, MaterialTone,
};
use twilight_theme::{ThemeIconSlot, ThemeMode};
use twilight_ui::native_style_scope::NativeStyleElement as _;
use twilight_ui::{CoverImg, PopoverSurface, ThemeIcon, ui_svg_icon, ui_svgs};

#[path = "player_resume.rs"]
mod resume;
#[path = "standard_player.rs"]
mod standard;
#[path = "standard_seek.rs"]
mod standard_seek;
pub(crate) use standard_seek::drag_lens;

pub(crate) const SVG_CAST_BROADCAST: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="2" fill="currentColor" stroke="none"/><path d="M16.24 7.76a6 6 0 0 1 0 8.49m-8.48-.01a6 6 0 0 1 0-8.49m11.31-2.82a10 10 0 0 1 0 14.14m-14.14 0a10 10 0 0 1 0-14.14"/></svg>"#;

/// Cast / DLNA receiver entry projected into [`CastDeckBridge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastDeckDevice {
    pub usn: String,
    pub name: String,
    pub protocol: String,
    pub manufacturer: String,
    pub model_name: String,
    pub active: bool,
}

impl CastDeckDevice {
    /// Returns the secondary label matching `HiFiSidebar.vue:1548-1552`.
    pub fn meta_label(&self) -> &str {
        if self.protocol.eq_ignore_ascii_case("chromecast") {
            "Chromecast"
        } else if !self.manufacturer.is_empty() {
            &self.manufacturer
        } else if !self.model_name.is_empty() {
            &self.model_name
        } else {
            "DLNA"
        }
    }
}

/// Actions dispatched from the `PlayerBar` Cast popover or HiFi `04 CAST / DLNA` card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastDeckAction {
    Refresh,
    CastTo(String),
    Stop,
}

/// GPUI Global bridging Cast/DLNA discovery and playback control into `PlayerBar` and `HiFiPanel`.
#[derive(Clone, Default)]
pub struct CastDeckBridge {
    pub occurrence: Option<String>,
    pub devices: Vec<CastDeckDevice>,
    pub target_name: Option<String>,
    pub busy: bool,
    pub can_cast: bool,
    pub error: Option<String>,
    pub on_action: Option<Arc<dyn Fn(CastDeckAction, &mut gpui::App) + Send + Sync>>,
}

impl gpui::Global for CastDeckBridge {}

impl CastDeckBridge {
    pub fn dispatch(&self, action: CastDeckAction, cx: &mut gpui::App) {
        if let Some(ref cb) = self.on_action {
            cb(action, cx);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CastPopoverOpen(pub bool);

impl gpui::Global for CastPopoverOpen {}

pub(crate) fn is_cast_popover_open(cx: &gpui::App) -> bool {
    cx.try_global::<CastPopoverOpen>().is_some_and(|s| s.0)
}

fn should_dismiss_cast_popover_on_mouse_down_out(
    trigger_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    mouse_pos: gpui::Point<gpui::Pixels>,
) -> bool {
    !trigger_bounds.is_some_and(|b| b.contains(&mouse_pos))
}

/// Path A action dispatched from `ToolsPanel` (`hifi_tools.rs`) to `dsp_deck_controller.rs`.
#[derive(Debug, Clone, PartialEq)]
pub enum HifiToolsAction {
    SetAbLoopA,
    SetAbLoopB,
    ToggleAbLoop,
    ClearAbLoop,
    AddBookmark(Option<String>),
    RenameBookmark { id: String, label: String },
    RemoveBookmark(String),
    JumpBookmark(String),
    AcceptResumeOffer,
    DismissResumeOffer,
}

/// GPUI Global bridging core A–B loop & bookmarks state into `ToolsPanel` and `PlayerBar`.
#[derive(Clone, Default)]
pub struct HifiToolsBridge {
    pub ab_loop: twilight_core::playback::AbLoopState,
    pub bookmarks: twilight_core::playback::BookmarksState,
    pub duration_sec: f64,
    pub position_sec: f64,
    pub on_action: Option<Arc<dyn Fn(HifiToolsAction, &mut gpui::App) + Send + Sync>>,
}

impl gpui::Global for HifiToolsBridge {}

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
/// Strip above the compact controls for the playing page's spectrum: 44px bars plus a little air.
pub const COMPACT_VISUALIZER_STAGE_HEIGHT_PX: f32 = 56.0;
/// Compact total height while the spectrum is shown; the controls below it keep `78px`.
pub const COMPACT_PLAYER_VISUALIZER_HEIGHT_PX: f32 = COMPACT_VISUALIZER_STAGE_HEIGHT_PX + 78.0;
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

/// All 15 rearrangeable controls assignable across left/center/right player bar regions (`src/shared/playerBarLayout.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerBarControlId {
    Cover,
    TrackInfo,
    Transport,
    PlayPause,
    Time,
    Favorite,
    AddToPlaylist,
    PlayMode,
    Volume,
    Queue,
    Hifi,
    Equalizer,
    DesktopLyrics,
    MiniPlayer,
    ExitPlayingPage,
}

/// Ordered canonical slice of all 15 `PlayerBarControlId` values.
pub const ALL_PLAYER_BAR_CONTROLS: &[PlayerBarControlId] = &[
    PlayerBarControlId::Cover,
    PlayerBarControlId::TrackInfo,
    PlayerBarControlId::Transport,
    PlayerBarControlId::PlayPause,
    PlayerBarControlId::Time,
    PlayerBarControlId::Favorite,
    PlayerBarControlId::AddToPlaylist,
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
                    PlayerBarControlId::AddToPlaylist,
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
                    PlayerBarControlId::AddToPlaylist,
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
/// The part of the window a docked sidebar takes from the floating bars. They centre in the
/// space to its right instead of sliding underneath it.
fn docked_inset(model: &ShellViewModel, vw: f32) -> f32 {
    let inset = model.window.player_inset_left;
    if inset.is_finite() { inset.clamp(0.0, vw) } else { 0.0 }
}

pub(crate) fn uses_liquid_glass(model: &ShellViewModel, shape: PlayerBarMode) -> bool {
    use twilight_theme::ComponentMaterialMode as Mode;
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    match model.player_bar_materials.as_ref().map(|m| m[usize::from(dark)].mode) {
        None | Some(Mode::Theme) => shape == PlayerBarMode::Standard && model.liquid_glass_chrome,
        Some(Mode::LiquidGlass) => true,
        _ => false,
    }
}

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
            let narrow = vw <= BREAKPOINT_NAVIGATION_DRAWER_PX;
            let inset = if narrow { 0.0 } else { docked_inset(model, vw) };
            let shell_avail = (vw
                - STANDARD_PLAYER_SIDE_MARGIN_PX * if narrow { 1. } else { 2. }
                - inset)
                .max(0.0);
            let bar_width = shell_avail.min(STANDARD_PLAYER_MAX_WIDTH_PX);
            let x = if narrow {
                0.
            } else {
                STANDARD_PLAYER_SIDE_MARGIN_PX + inset + (shell_avail - bar_width) * 0.5
            };
            let y = (vh - STANDARD_PLAYER_BOTTOM_PX - height).max(0.0);
            let glass = uses_liquid_glass(model, presentation.mode);
            let padding_x = 10.0;
            let column_gap = if vw <= BREAKPOINT_NAVIGATION_DRAWER_PX {
                12.0
            } else {
                22.0
            };
            PlayerBarGeometry {
                presentation,
                bounds: ShellRect::new(x, y, bar_width, height),
                corner_radii: ShellCornerRadii::all(if glass { height * 0.5 } else { STANDARD_PLAYER_RADIUS_PX }),
                padding_x_px: padding_x,
                column_gap_px: column_gap,
                visualizer_stage_height_px: 0.0,
                cover_size_px: (height - 20.0).max(0.0),
                cover_radius_px: if glass { (height - 20.0) * 0.5 } else { 10.0 },
                bottom_clearance_px: (vh - y + 8.0).ceil(),
                hidden_translate_y_px: height + 24.0,
            }
        }
        PlayerBarMode::Mini => {
            let height = MINI_PLAYER_HEIGHT_PX;
            let inset = docked_inset(model, vw);
            let shell_avail = (vw - STANDARD_PLAYER_SIDE_MARGIN_PX * 2.0 - inset).max(0.0);
            let inner_avail = (shell_avail - MINI_PLAYER_WIDTH_INSET_PX).max(0.0);
            let bar_width = inner_avail.min(MINI_PLAYER_MAX_WIDTH_PX);
            let x = (STANDARD_PLAYER_SIDE_MARGIN_PX + inset + (shell_avail - bar_width) * 0.5).max(0.0);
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
                COMPACT_PLAYER_VISUALIZER_HEIGHT_PX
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

/// CSS translateY with reversible transitions; progress 0 is shown, 1 is tucked.
#[derive(Default)]
pub(crate) struct BarSlide {
    position: f32,
    from: f32,
    to: f32,
    elapsed: u32,
}
impl BarSlide {
    pub fn in_flight(&self) -> bool {
        (self.to - self.position).abs() > 1e-5
    }
    pub fn step(&mut self, target: f32, dt: u32, duration: u32) -> f32 {
        if self.to != target {
            self.from = self.position;
            self.to = target;
            self.elapsed = 0;
        } else {
            self.elapsed = self.elapsed.saturating_add(dt);
        }
        if duration == 0 || self.elapsed >= duration {
            self.position = self.to;
        } else if self.in_flight() {
            let ease = twilight_ui::CubicBezier {
                x1: 0.22,
                y1: 1.,
                x2: 0.36,
                y2: 1.,
            };
            self.position = self.from
                + (self.to - self.from) * ease.sample(self.elapsed as f32 / duration as f32);
        }
        self.position
    }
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

pub(crate) fn volume_accent(model: &ShellViewModel) -> Hsla {
    rgb(if model.hifi.use_cover_theme {
        model.hifi.cover_color.unwrap_or(0x1a73e8)
    } else {
        0x7c4dff
    })
    .into()
}

/// The custom playing surface also owns the foreground of its surrounding chrome.
pub(crate) fn custom_player_colors(
    theme: &twilight_ui::ActiveThemeState,
) -> Option<(Hsla, Hsla, Hsla)> {
    let resolved = theme.resolved_page_background(Some(twilight_theme::AppBackgroundPage::Player));
    if !resolved.custom_background {
        return None;
    }
    let tone = if theme.tone == twilight_theme::ThemeTone::Dark {
        twilight_theme::AppearanceLayerTone::Dark
    } else {
        twilight_theme::AppearanceLayerTone::Light
    };
    let vars = twilight_theme::background_css_variables(&resolved.background, tone);
    Some((
        twilight_ui::parse_css_color(&vars["--appearance-color"])?,
        twilight_ui::parse_css_color(&vars["--appearance-text"])?,
        twilight_ui::parse_css_color(&vars["--appearance-muted"])?,
    ))
}

const COMPACT_DARK_SURFACE: gpui::Rgba = gpui::Rgba { r: 0x24 as f32 / 255., g: 0x24 as f32 / 255., b: 0x24 as f32 / 255., a: 1. };

/// The bar's own fill. With a spectrum above the controls it stays clear and the backing paints.
fn solid_bar_background(pigment: Hsla, stage: f32) -> Hsla {
    if stage > 0. {
        rgba(0x00000000).into()
    } else {
        Hsla { a: 1., ..pigment }
    }
}

fn bar_palette(model: &ShellViewModel, shape: PlayerBarMode) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let bg = if shape == PlayerBarMode::Compact {
        if model.window.immersive && model.compact_visualizer_enabled {
            rgba(0x00000000).into()
        } else if dark {
            COMPACT_DARK_SURFACE.into()
        } else {
            rgb(0xf8fafc).into()
        }
    } else if model.liquid_glass_chrome {
        if dark {
            rgba(0x16181ecc).into()
        } else {
            rgba(0xf8fafce6).into()
        }
    } else if dark {
        rgba(0x101113b8).into()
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
    let accent: Hsla = volume_accent(model);
    let surface_chip: Hsla = if dark {
        rgba(0xffffff16).into()
    } else {
        rgba(0x0f172a10).into()
    };
    (bg, ink, muted, accent, surface_chip)
}

fn format_mm_ss(sec: f64) -> String {
    let total = displayed_whole_seconds(sec);
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

fn displayed_whole_seconds(sec: f64) -> u64 {
    if sec.is_finite() && sec > 0.0 {
        sec.floor() as u64
    } else {
        0
    }
}

fn progress_ratio(position: f64, duration: f64) -> f32 {
    if duration.is_finite() && duration > 0.0 {
        (position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

fn played_waveform_bars(count: usize, ratio: f32) -> usize {
    // Find the first unplayed bar using the rail's existing f32 division.
    let (mut first, mut end) = (0, count);
    while first < end {
        let index = first + (end - first) / 2;
        if index as f32 / count as f32 <= ratio {
            first = index + 1;
        } else {
            end = index;
        }
    }
    first
}

pub(crate) fn position_changes_progress(
    previous: f64,
    next: f64,
    duration: f64,
    track_width_px: f32,
    mode: PlayerBarMode,
    waveform_bars: usize,
) -> bool {
    if displayed_whole_seconds(previous) != displayed_whole_seconds(next) {
        return true;
    }
    let previous = progress_ratio(previous, duration);
    let next = progress_ratio(next, duration);
    if mode == PlayerBarMode::Standard {
        // The standard rail derives its text and waveform colors from the ratio.
        if displayed_whole_seconds(f64::from(previous) * duration)
            != displayed_whole_seconds(f64::from(next) * duration)
        {
            return true;
        }
        if played_waveform_bars(waveform_bars, previous)
            != played_waveform_bars(waveform_bars, next)
        {
            return true;
        }
    }
    // Compare against fixed pixel buckets so many subpixel steps accumulate.
    (previous * track_width_px).floor() != (next * track_width_px).floor()
}

#[cfg(test)]
#[test]
fn waveform_played_bars_include_the_threshold() {
    let bars: usize = 120;
    assert_eq!(played_waveform_bars(0, 0.5), 0);
    assert_eq!(played_waveform_bars(bars, 0.0), 1);
    assert_eq!(played_waveform_bars(bars, 1.0), bars);
    for i in 1..bars {
        let threshold = i as f32 / bars as f32;
        assert_eq!(played_waveform_bars(bars, threshold), i + 1);
        assert_eq!(played_waveform_bars(bars, threshold.next_down()), i);
    }
}

#[cfg(test)]
#[test]
fn position_updates_only_when_progress_changes() {
    let standard = PlayerBarMode::Standard;
    assert!(!position_changes_progress(10.1, 10.2, 200.0, 100.0, standard, 0));
    assert!(position_changes_progress(10.9, 11.1, 200.0, 100.0, standard, 0));
    assert!(position_changes_progress(10.49, 10.51, 100.0, 200.0, standard, 0));
    assert!(position_changes_progress(10.49, 10.51, 21.0, 1.0, standard, 120));

    let ordinary_playback = (1..=200)
        .map(|tick| (f64::from(tick - 1) / 20.0, f64::from(tick) / 20.0))
        .filter(|&(previous, next)| {
            position_changes_progress(previous, next, 240.0, 400.0, standard, 0)
        })
        .count();
    assert!((16..30).contains(&ordinary_playback), "{ordinary_playback}");
}

fn control_icon_button(
    standard: bool,
    dark: bool,
    glass: bool,
    custom_ink: Option<Hsla>,
    locale: twilight_core::AppLocale,
    id: impl Into<gpui::ElementId>,
    slot: ThemeIconSlot,
    icon_size_px: f32,
    button_size_px: f32,
    active: bool,
    ink: Hsla,
    active_color: Hsla,
    hover_bg: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let favorite = matches!(
        &action,
        ShellAction::ToggleFavorite | ShellAction::ToggleOccurrenceFavorite(_)
    );
    let hover_bg = if standard {
        standard::control_hover(dark, custom_ink, &action)
    } else {
        hover_bg
    };
    let fg = if active {
        active_color
    } else if standard {
        standard::control_color(dark, glass, custom_ink, &action)
    } else {
        ink.opacity(0.76)
    };
    let id = id.into();
    let audit_id = id.to_string();
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let label = match &action {
        ShellAction::PreviousTrack => {
            if is_en {
                "Previous"
            } else {
                "上一首"
            }
        }
        ShellAction::NextTrack => {
            if is_en {
                "Next"
            } else {
                "下一首"
            }
        }
        ShellAction::TogglePlayPause => {
            if slot == ThemeIconSlot::PlaybackPause {
                if is_en { "Pause" } else { "暂停" }
            } else if is_en {
                "Play"
            } else {
                "播放"
            }
        }
        ShellAction::ToggleFavorite | ShellAction::ToggleOccurrenceFavorite(_) => {
            if active {
                if is_en { "Unlike" } else { "取消喜欢" }
            } else if is_en {
                "Like"
            } else {
                "喜欢"
            }
        }
        ShellAction::QueueAddEntryToPlaylist { .. } => {
            if is_en {
                "Add to playlist"
            } else {
                "加入歌单"
            }
        }
        ShellAction::CyclePlayMode => match slot {
            ThemeIconSlot::PlaybackListLoop => {
                if is_en {
                    "List loop"
                } else {
                    "列表循环"
                }
            }
            ThemeIconSlot::PlaybackRepeat => {
                if is_en {
                    "Repeat one"
                } else {
                    "单曲循环"
                }
            }
            ThemeIconSlot::PlaybackShuffle => {
                if is_en {
                    "Shuffle"
                } else {
                    "随机播放"
                }
            }
            ThemeIconSlot::PlaybackHeart => {
                if is_en {
                    "Heart mode"
                } else {
                    "心动模式"
                }
            }
            _ => {
                if is_en {
                    "Sequential"
                } else {
                    "顺序播放"
                }
            }
        },
        ShellAction::ToggleVolumeDrawer => {
            if is_en {
                "Volume"
            } else {
                "音量控制"
            }
        }
        ShellAction::ToggleQueueDrawer => {
            if is_en {
                "Queue"
            } else {
                "播放列表"
            }
        }
        ShellAction::ToggleHifiPanel => {
            if is_en {
                "HiFi Console"
            } else {
                "HiFi 控制台"
            }
        }
        ShellAction::OpenEqualizer => {
            if is_en {
                "Equalizer"
            } else {
                "均衡器"
            }
        }
        ShellAction::ToggleDesktopLyrics => {
            if is_en {
                "Desktop Lyrics"
            } else {
                "桌面歌词"
            }
        }
        ShellAction::OpenMiniPlayer => {
            if is_en {
                "Switch to Mini Player"
            } else {
                "切换到迷你播放器"
            }
        }
        ShellAction::ExitPlayingPage => {
            if is_en {
                "Exit Playing Page"
            } else {
                "退出播放页"
            }
        }
        _ => {
            if is_en {
                "Playback controls"
            } else {
                "播放控制"
            }
        }
    };
    let mut classes = match &action {
        ShellAction::PreviousTrack => vec!["ctrl-btn", "previous-button"],
        ShellAction::NextTrack => vec!["ctrl-btn", "next-button"],
        ShellAction::ToggleVolumeDrawer => vec!["icon-btn", "volume-control-button"],
        ShellAction::ToggleFavorite | ShellAction::ToggleOccurrenceFavorite(_) => {
            vec!["icon-btn", "favorite-btn", "player-misc-icon"]
        }
        ShellAction::CyclePlayMode => vec!["ctrl-btn", "mode-btn-right", "player-misc-icon"],
        ShellAction::QueueAddEntryToPlaylist { .. } => {
            vec!["icon-btn", "add-to-playlist-btn", "player-misc-icon"]
        }
        ShellAction::ToggleQueueDrawer => vec!["icon-btn", "track-menu-button"],
        ShellAction::ToggleHifiPanel => vec!["icon-btn", "player-misc-icon", "hifi-toggle-button"],
        ShellAction::OpenEqualizer => vec!["icon-btn", "equalizer-btn", "player-misc-icon"],
        ShellAction::ToggleDesktopLyrics => {
            vec!["icon-btn", "desktop-lyrics-btn", "player-misc-icon"]
        }
        ShellAction::OpenMiniPlayer => vec!["icon-btn", "mini-player-btn", "player-misc-icon"],
        ShellAction::ExitPlayingPage => vec!["icon-btn", "playing-page-exit-button"],
        _ => vec!["icon-btn"],
    };
    if active {
        classes.push("active");
    }
    let button = div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx)
        })
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .when(favorite, |button| button.aria_toggled(active.into()))
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .w(px(button_size_px))
        .h(px(button_size_px))
        .flex_shrink_0()
        .rounded_full()
        .cursor_pointer()
        .bg(if active && !(standard && favorite) {
            active_color.opacity(0.14)
        } else {
            rgba(0x00000000).into()
        })
        .on_click(move |_ev, _w, cx| {
            cx.stop_propagation();
            actions.dispatch(&action);
        })
        .text_color(fg)
        .child(shell_css::Icon(slot, icon_size_px));
    shell_css::button(
        button,
        &classes,
        PLAYER,
        Some(hover_bg),
        Some((1., active_color)),
    )
    .into_any_element()
}

fn play_mode_icon_slot(mode: PlayModeKind) -> ThemeIconSlot {
    match mode {
        PlayModeKind::Sequential => ThemeIconSlot::PlaybackSequential,
        PlayModeKind::ListLoop => ThemeIconSlot::PlaybackListLoop,
        PlayModeKind::RepeatOne => ThemeIconSlot::PlaybackRepeat,
        PlayModeKind::Shuffle => ThemeIconSlot::PlaybackShuffle,
        PlayModeKind::Heart => ThemeIconSlot::PlaybackHeart,
    }
}

fn render_play_pill(
    locale: twilight_core::AppLocale,
    id: &'static str,
    mode: PlayerBarMode,
    is_playing: bool,
    dark: bool,
    floating: bool,
    custom_ink: Option<Hsla>,
    ink: Hsla,
    accent: Hsla,
    actions: ShellActions,
) -> AnyElement {
    let play_slot = if is_playing {
        ThemeIconSlot::PlaybackPause
    } else {
        ThemeIconSlot::PlaybackPlay
    };
    let normalized = Hsla {
        s: (accent.s * 0.56 + 0.18).clamp(0.32, 0.64),
        l: (accent.l * 0.42 + 0.25).clamp(0.34, 0.52),
        ..accent
    };
    let (pill_w, pill_h, icon_sz, pill_bg, pill_hover, icon_fg): (f32, f32, f32, Hsla, Hsla, Hsla) =
        match mode {
            PlayerBarMode::Compact => (
                40.0,
                40.0,
                16.5,
                normalized,
                normalized.opacity(0.88),
                rgb(0xffffff).into(),
            ),
            PlayerBarMode::Standard if floating && !dark => (
                60., 32., 18., ink.opacity(0.84), ink, Hsla::white(),
            ),
            PlayerBarMode::Standard if floating => (
                60., 32., 18., ink.opacity(0.17), ink.opacity(0.26), ink,
            ),
            PlayerBarMode::Standard => {
                if let Some(text) = custom_ink {
                    (60., 32., 18., text.opacity(0.08), text.opacity(0.14), text)
                } else if dark {
                    (
                        60.0,
                        32.0,
                        18.0,
                        rgba(0xf7f7f214).into(),
                        rgba(0xf7f7f230).into(),
                        rgb(0xf7f7f2).into(),
                    )
                } else {
                    (
                        60.0,
                        32.0,
                        18.0,
                        rgba(0x0f172a14).into(),
                        rgba(0x0f172a24).into(),
                        ink,
                    )
                }
            }
            PlayerBarMode::Mini => (
                26.0,
                26.0,
                12.0,
                Hsla::transparent_black(),
                ink.opacity(0.08),
                ink,
            ),
        };

    let button = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(match (locale, is_playing) {
            (twilight_core::AppLocale::EnUs, true) => "Pause",
            (twilight_core::AppLocale::EnUs, false) => "Play",
            (twilight_core::AppLocale::ZhCn, true) => "暂停",
            (twilight_core::AppLocale::ZhCn, false) => "播放",
        })
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .w(px(pill_w))
        .h(px(pill_h))
        .flex_shrink_0()
        .rounded_full()
        .when(mode == PlayerBarMode::Mini, |pill| pill.rounded(px(5.0)))
        .cursor_pointer()
        .bg(pill_bg)
        .on_click(move |_ev, _w, cx| {
            cx.stop_propagation();
            actions.dispatch(&ShellAction::TogglePlayPause);
        })
        .text_color(icon_fg)
        .child(shell_css::Icon(play_slot, icon_sz));
    let mut classes = if mode == PlayerBarMode::Mini {
        vec!["mini-play-button"]
    } else {
        vec!["ctrl-btn", "btn-play"]
    };
    if is_playing {
        classes.push("is-playing");
    }
    shell_css::button(
        button,
        &classes,
        PLAYER,
        Some(pill_hover),
        Some((1., accent)),
    )
    .into_any_element()
}

// PlayerBar.vue renders a dedicated, inert presentation until a track is selected.
// Keep an existing queue reachable after removal of its current occurrence.
fn idle_standard_regions(has_queue: bool) -> PlayerBarRegions {
    use PlayerBarControlId::*;
    let mut right = vec![PlayMode, Volume];
    if has_queue {
        right.push(Queue);
    }
    right.push(DesktopLyrics);
    PlayerBarRegions {
        left: vec![Cover, TrackInfo],
        center: vec![Transport],
        right,
    }
}

fn idle_control(id: &'static str, width: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(width))
        .h(px(32.))
        .flex_shrink_0()
        .flex()
        .justify_center()
        .items_center()
}

const COVER_LIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="g" cx="35%" cy="30%" r="38%"><stop stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="0"/></radialGradient></defs><rect width="100" height="100" fill="url(#g)"/></svg>"##;
const SEQUENTIAL_PLAYBACK: &[u8] =
    include_bytes!("../../../resources/gpui/sequential-playback.svg");

fn standard_idle_control(
    locale: twilight_core::AppLocale,
    control: PlayerBarControlId,
    geometry: &PlayerBarGeometry,
    dark: bool,
    ink: Hsla,
    muted: Hsla,
) -> Option<AnyElement> {
    use PlayerBarControlId::*;
    let control_color = if dark {
        rgb(0x70757d).into()
    } else {
        muted.opacity(0.65)
    };
    let text_color = if dark { rgb(0xeceef0).into() } else { ink };
    let subdued = if dark { rgb(0x7c899b).into() } else { muted };
    Some(match control {
        Cover => div()
            .id("pb-cover-empty")
            .size(px(geometry.cover_size_px))
            .rounded(px(geometry.cover_radius_px))
            .relative()
            .overflow_hidden()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(linear_gradient(
                135.,
                linear_color_stop(
                    if dark {
                        rgba(0x38bdf824)
                    } else {
                        rgba(0x2563eb29)
                    },
                    0.,
                ),
                linear_color_stop(
                    if dark {
                        rgba(0x6366f11f)
                    } else {
                        rgba(0x0d94881f)
                    },
                    1.,
                ),
            ))
            .child(
                gpui::svg()
                    .data(COVER_LIGHT)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .text_color(if dark {
                        rgba(0xffffff1f)
                    } else {
                        rgba(0xffffffe6)
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(geometry.cover_radius_px))
                    .border_1()
                    .border_color(if dark {
                        rgba(0xffffff0f)
                    } else {
                        rgba(0x0f172a0a)
                    }),
            )
            .child(
                ThemeIcon::new(ThemeIconSlot::PlaybackQueue)
                    .size(px(14.))
                    .color(if dark { rgb(0xf7f7f2).into() } else { ink }),
            )
            .into_any_element(),
        TrackInfo => div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_hidden()
            .child(
                div()
                    .id("pb-track-title")
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(16.))
                    .line_height(px(20.48))
                    .font_weight(FontWeight::BLACK)
                    .text_color(text_color)
                    .child(match locale {
                        twilight_core::AppLocale::EnUs => "Select a song to play",
                        twilight_core::AppLocale::ZhCn => "选择歌曲开始播放",
                    }),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.))
                    .line_height(px(16.2))
                    .font_weight(FontWeight::BOLD)
                    .text_color(subdued)
                    .child(match locale {
                        twilight_core::AppLocale::EnUs => "Local music & streaming",
                        twilight_core::AppLocale::ZhCn => "本地音乐与流媒体",
                    }),
            )
            .into_any_element(),
        Transport => {
            let arrows = if dark {
                rgb(0x4f5358).into()
            } else {
                muted.opacity(0.5)
            };
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    idle_control("pb-prev", 32.).child(
                        ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                            .size(px(16.5))
                            .color(arrows),
                    ),
                )
                .child(
                    idle_control("pb-play-pause", 60.)
                        .rounded_full()
                        .bg(if dark {
                            rgba(0xffffff0b)
                        } else {
                            rgba(0x0f172a0a)
                        })
                        .child(
                            ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                .size(px(18.))
                                .color(if dark {
                                    rgb(0x858584).into()
                                } else {
                                    ink.opacity(0.5)
                                }),
                        ),
                )
                .child(
                    idle_control("pb-next", 32.).child(
                        ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                            .size(px(16.5))
                            .color(arrows),
                    ),
                )
                .into_any_element()
        }
        PlayMode => idle_control("pb-mode", 32.)
            .child(ui_svg_icon(
                SEQUENTIAL_PLAYBACK,
                px(18.),
                if dark {
                    rgb(0x636365).into()
                } else {
                    ink.opacity(0.4)
                },
            ))
            .into_any_element(),
        Volume => idle_control("pb-volume", 32.)
            .child(
                ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                    .size(px(18.))
                    .color(control_color),
            )
            .into_any_element(),
        DesktopLyrics => idle_control("pb-dlyrics", 32.)
            .text_size(px(15.))
            .font_weight(FontWeight::BOLD)
            .text_color(control_color)
            .child(match locale {
                twilight_core::AppLocale::EnUs => "Lyc",
                twilight_core::AppLocale::ZhCn => "词",
            })
            .into_any_element(),
        _ => return None,
    })
}

fn render_player_control(
    control: PlayerBarControlId,
    geometry: &PlayerBarGeometry,
    model: &ShellViewModel,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    chip_bg: Hsla,
    custom_ink: Option<Hsla>,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> Option<AnyElement> {
    let pb = &model.playback;
    let locale = model.locale;
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let is_empty = pb.track_id.is_none();
    let is_standard = geometry.presentation.mode == PlayerBarMode::Standard;
    let floating = is_standard && uses_liquid_glass(model, geometry.presentation.mode);
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive
        || (floating && ink.l > 0.5);
    if is_standard && is_empty && control != PlayerBarControlId::Queue {
        return standard_idle_control(locale, control, geometry, dark, ink, muted);
    }
    let btn_box = if geometry.presentation.mode == PlayerBarMode::Mini {
        24.0
    } else if geometry.presentation.mode == PlayerBarMode::Compact {
        32.0
    } else {
        32.0
    };
    let icon_px = if geometry.presentation.mode == PlayerBarMode::Mini {
        15.0
    } else if is_standard {
        18.0
    } else {
        16.5
    };

    match control {
        PlayerBarControlId::Cover => {
            if is_empty {
                return Some(
                    div()
                        .id("pb-cover-empty")
                        .w(px(geometry.cover_size_px))
                        .h(px(geometry.cover_size_px))
                        .rounded(px(geometry.cover_radius_px))
                        .bg(if dark {
                            rgba(0x1f2738cc)
                        } else {
                            rgba(0xe2e8f0cc)
                        })
                        .border_1()
                        .border_color(if dark {
                            rgba(0xffffff12)
                        } else {
                            rgba(0x0f172a12)
                        })
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            ThemeIcon::new(ThemeIconSlot::PlaybackQueue)
                                .size(px(17.0))
                                .color(if dark { rgb(0x94a3b8) } else { rgb(0x64748b) }),
                        )
                        .into_any_element(),
                );
            }
            let act = actions.clone();
            Some(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("pb-cover".into(), b, cx)
                    })
                    .id("pb-cover").role(gpui::Role::Button).aria_label(if is_en { "Now playing" } else { "正在播放" }).focusable().tab_stop(true)
                    .w(px(geometry.cover_size_px))
                    .h(px(geometry.cover_size_px))
                    .rounded(px(geometry.cover_radius_px))
                    .overflow_hidden()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .on_click(move |_ev, _w, cx| {
                        cx.stop_propagation();
                        act.dispatch(&ShellAction::TogglePlayingPage);
                    })
                    .child(twilight_ui::playback_surface_motion::cover(if is_standard {
                        crate::hub_pages::search_page::cover_image(
                            pb.cover_url.as_deref(),
                            px(geometry.cover_size_px),
                            px(geometry.cover_radius_px),
                            model.theme_mode == ThemeMode::Dark,
                        )
                    } else {
                        CoverImg::new(
                            pb.cover_url.clone(),
                            px(geometry.cover_size_px),
                            px(geometry.cover_radius_px),
                        )
                        .fallback_slot(ThemeIconSlot::NavigationSongs)
                        .into_any_element()
                    }, false, pb.cover_url.clone(), geometry.cover_radius_px))
                    .into_any_element(),
            )
        }
        PlayerBarControlId::TrackInfo => {
            let act_title = actions.clone();
            let title_text = if is_empty {
                if is_en {
                    "Select a song to play"
                } else {
                    "选择歌曲开始播放"
                }
                .to_string()
            } else {
                pb.title.clone()
            };
            let regions = model
                .player_bar_layout
                .regions_for(geometry.presentation.mode);
            let title_opens = !is_empty
                && !regions
                    .left
                    .iter()
                    .chain(&regions.center)
                    .chain(&regions.right)
                    .any(|c| *c == PlayerBarControlId::Cover);
            let mut credits = div()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .overflow_hidden();
            let people = if pb.artist_credits.is_empty() {
                pb.artist
                    .split(" / ")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| (s.to_owned(), None))
                    .collect()
            } else {
                pb.artist_credits.clone()
            };
            if is_empty {
                credits = credits.child(if is_en {
                    "Local music & streaming"
                } else {
                    "本地音乐与流媒体"
                })
            } else {
                for (i, (name, native_id)) in people.into_iter().enumerate() {
                    if i > 0 {
                        credits = credits.child(div().flex_shrink_0().child(" / "));
                    }
                    let bus = actions.clone();
                    let occurrence = model.queue.selected_entry_id.clone().unwrap_or_default();
                    let action = ShellAction::OpenPlaybackArtist {
                        occurrence,
                        name: name.clone(),
                        native_id,
                    };
                    let audit = format!("pb-artist-{i}");
                    credits = credits.child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                twilight_ui::audit::record(audit.clone(), b, cx)
                            })
                            .id(("pb-artist", i))
                            .role(gpui::Role::Button)
                            .aria_label(if is_en {
                                format!("Open artist: {name}")
                            } else {
                                format!("打开歌手：{name}")
                            })
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .min_w_0()
                            .whitespace_nowrap()
                            .when(!is_standard, |d| d.text_ellipsis())
                            .hover(move |s| s.text_color(accent))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                bus.dispatch(&action)
                            })
                            .child(if is_standard {
                                standard::ClippedLabel(name).into_any_element()
                            } else {
                                name.into_any_element()
                            }),
                    );
                }
            }
            let mut title_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .min_w(px(0.0))
                .overflow_hidden()
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("pb-title".into(), b, cx)
                        })
                        .id("pb-track-title")
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .when(!is_standard, |d| d.text_ellipsis())
                        .text_size(px(if is_standard { 16. } else { 14. }))
                        .font_weight(if is_standard {
                            FontWeight::BLACK
                        } else {
                            FontWeight::BOLD
                        })
                        .when(is_standard, |d| d.line_height(px(20.48)))
                        .text_color(if is_standard {
                            if let Some(text) = custom_ink {
                                text
                            } else if model.window.immersive {
                                rgb(0xf4f7fb).into()
                            } else if dark {
                                rgba(0xf8fafcf2).into()
                            } else {
                                rgb(0x475569).into()
                            }
                        } else {
                            ink
                        })
                        .when(title_opens, |d| {
                            d.role(gpui::Role::Button)
                                .aria_label(if is_en {
                                    "Open playing page"
                                } else {
                                    "打开播放页面"
                                })
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    act_title.dispatch(&ShellAction::TogglePlayingPage)
                                })
                        })
                        .child(if is_standard {
                            standard::ClippedLabel(title_text).into_any_element()
                        } else {
                            title_text.into_any_element()
                        })
                        .css_scope(
                            if title_opens { "button" } else { "div" },
                            if title_opens {
                                &["player-title", "player-title-button"]
                            } else {
                                &["player-title"]
                            },
                        )
                        .css_attribute(PLAYER, ""),
                );
            if pb.is_live || pb.is_buffering {
                title_row = title_row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(if pb.is_buffering {
                            rgb(0xd97706)
                        } else {
                            rgb(0xdc2626)
                        })
                        .text_size(px(9.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xffffff))
                        .child(player_bar_live_badge_label_for(locale, pb)),
                );
            }
            let stream_subtitle =
                player_bar_stream_subtitle(pb, geometry.presentation.mode, is_empty);
            let mut info_col = div()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(if stream_subtitle.is_some() { 1.0 } else { 2.0 }))
                .min_w(px(0.0))
                .overflow_hidden()
                .child(title_row)
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .when(!is_standard, |d| d.text_ellipsis())
                        .text_size(px(12.0))
                        .font_weight(if is_standard {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .when(is_standard, |d| d.line_height(px(16.2)))
                        .text_color(if is_standard {
                            if custom_ink.is_some() {
                                muted
                            } else if model.window.immersive {
                                rgba(0xffffffb3).into()
                            } else if dark {
                                rgba(0x94a3b8d1).into()
                            } else {
                                rgb(0x999999).into()
                            }
                        } else {
                            muted
                        })
                        .child(credits)
                        .css_scope("div", &["player-artists"])
                        .css_attribute(PLAYER, ""),
                );
            if let Some(stream_title) = stream_subtitle {
                let tip = stream_title.clone();
                info_col = info_col.child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("pb-stream-now-playing".into(), b, cx)
                        })
                        .id("pb-stream-now-playing")
                        .max_w(px(260.0))
                        .mt(px(1.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.0))
                        .line_height(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0x7c8aa5))
                        .aria_label(stream_title.clone())
                        .tooltip(move |_, cx| cx.new(|_| StreamTitleTooltip(tip.clone())).into())
                        .child(stream_title),
                );
            }
            Some(
                shell_css::surface(info_col, "div", &["player-track-info"], PLAYER)
                    .into_any_element(),
            )
        }
        PlayerBarControlId::Transport => {
            let transport_actions = if is_empty {
                ShellActions::default()
            } else {
                actions.clone()
            };
            let prev = control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-prev",
                ThemeIconSlot::PlaybackPrevious,
                if is_standard { 18. } else { 16.5 },
                if geometry.presentation.mode == PlayerBarMode::Compact {
                    34.
                } else {
                    32.
                },
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::PreviousTrack,
                transport_actions.clone(),
            );
            let play = render_play_pill(
                locale,
                "pb-play-pause",
                geometry.presentation.mode,
                pb.is_playing,
                dark,
                floating,
                custom_ink,
                ink,
                accent,
                transport_actions.clone(),
            );
            let next = control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-next",
                ThemeIconSlot::PlaybackNext,
                if is_standard { 18. } else { 16.5 },
                if geometry.presentation.mode == PlayerBarMode::Compact {
                    34.
                } else {
                    32.
                },
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::NextTrack,
                transport_actions,
            );
            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .when(is_empty, |row| row.opacity(0.5))
                    .gap(px(if is_standard {
                        10.
                    } else if geometry.presentation.mode == PlayerBarMode::Compact {
                        8.
                    } else {
                        6.
                    }))
                    .child(prev)
                    .child(play)
                    .child(next)
                    .css_scope("div", &["player-controls"])
                    .css_attribute(PLAYER, "")
                    .into_any_element(),
            )
        }
        PlayerBarControlId::PlayPause => Some(render_play_pill(
            locale,
            "pb-single-play",
            PlayerBarMode::Mini,
            pb.is_playing,
            dark,
            false,
            custom_ink,
            ink,
            accent,
            actions.clone(),
        )),
        PlayerBarControlId::Time => {
            let text = if pb.is_live {
                "LIVE".to_string()
            } else {
                format!(
                    "{}/{}",
                    format_mm_ss(pb.position_sec),
                    format_mm_ss(pb.duration_sec)
                )
            };
            Some(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .whitespace_nowrap()
                    .mr(px(6.0))
                    .child(text)
                    .into_any_element(),
            )
        }
        PlayerBarControlId::Favorite => {
            if is_empty || !pb.favorite_supported {
                return None;
            }
            let slot = if pb.is_favorite {
                ThemeIconSlot::PlaybackFavoriteActive
            } else {
                ThemeIconSlot::PlaybackFavorite
            };
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-fav",
                slot,
                icon_px,
                btn_box,
                pb.is_favorite,
                ink,
                rgb(if is_standard { 0xdb2777 } else { 0xf43f5e }).into(),
                chip_bg,
                model
                    .queue
                    .selected_entry_id
                    .clone()
                    .map(ShellAction::ToggleOccurrenceFavorite)
                    .unwrap_or(ShellAction::ToggleFavorite),
                actions.clone(),
            ))
        }
        PlayerBarControlId::AddToPlaylist => {
            // The picker works on a queue entry, and a live stream is not a song to keep.
            let entry_id = model
                .queue
                .selected_entry_id
                .clone()
                .filter(|_| !is_empty && !pb.is_live)?;
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-add-playlist",
                ThemeIconSlot::LibraryAdd,
                icon_px,
                btn_box,
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::QueueAddEntryToPlaylist {
                    queue_id: model.queue.queue_id.clone(),
                    revision: model.queue.revision,
                    entry_id,
                },
                actions.clone(),
            ))
        }
        PlayerBarControlId::PlayMode => {
            if pb.play_mode == PlayModeKind::Sequential {
                let act = actions.clone();
                Some(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("pb-mode".into(), b, cx);
                        })
                        .id("pb-mode")
                        .role(gpui::Role::Button)
                        .aria_label(if is_en { "Sequential" } else { "顺序播放" })
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.border_1().border_color(accent))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(btn_box))
                        .h(px(btn_box))
                        .flex_shrink_0()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(if is_standard {
                                standard::control_hover(
                                    dark,
                                    custom_ink,
                                    &ShellAction::CyclePlayMode,
                                )
                            } else {
                                chip_bg
                            })
                        })
                        .on_click(move |_ev, _w, cx| {
                            cx.stop_propagation();
                            act.dispatch(&ShellAction::CyclePlayMode);
                        })
                        .child(ui_svg_icon(
                            ui_svgs::SEQUENTIAL_ARROW,
                            px(icon_px),
                            if is_standard {
                                standard::control_color(
                                    dark,
                                    model.window.immersive,
                                    custom_ink,
                                    &ShellAction::CyclePlayMode,
                                )
                            } else {
                                ink.opacity(0.76)
                            },
                        ))
                        .into_any_element(),
                )
            } else {
                Some(control_icon_button(
                    is_standard,
                    dark,
                    model.window.immersive,
                    custom_ink,
                    locale,
                    "pb-mode",
                    play_mode_icon_slot(pb.play_mode),
                    icon_px,
                    btn_box,
                    pb.play_mode == PlayModeKind::Heart,
                    ink,
                    rgb(0xf43f5e).into(),
                    chip_bg,
                    ShellAction::CyclePlayMode,
                    actions.clone(),
                ))
            }
        }
        PlayerBarControlId::Volume => {
            let size = if is_standard { 32. } else { btn_box };
            let selected = model.volume_drawer_open;
            let solid_dark = dark && !floating && !model.liquid_glass_chrome && !model.window.immersive;
            let active_color = if floating && !dark {
                Hsla::white()
            } else if solid_dark {
                rgba(0xf8fafcf5).into()
            } else {
                accent
            };
            let fg = if selected {
                active_color
            } else if solid_dark {
                rgba(0xcbd5e1d1).into()
            } else if is_standard {
                standard::control_color(
                    dark,
                    model.window.immersive,
                    custom_ink,
                    &ShellAction::ToggleVolumeDrawer,
                )
            } else {
                ink.opacity(0.76)
            };
            let bg = if !selected {
                rgba(0x00000000).into()
            } else if floating && !dark {
                ink.opacity(0.84)
            } else if solid_dark {
                rgba(0xffffff2e).into()
            } else if is_standard && !dark {
                rgba(0x2563eb14).into()
            } else {
                accent.opacity(0.12)
            };
            let click = actions.clone();
            let button = div()
                .id("pb-volume")
                .role(gpui::Role::Button)
                .aria_label(if is_en { "Volume" } else { "音量控制" })
                .aria_expanded(selected)
                .relative()
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_1().border_color(accent))
                .flex()
                .items_center()
                .justify_center()
                .size(px(size))
                .rounded_full()
                .cursor_pointer()
                .bg(bg)
                .hover(move |s| s.bg(if selected { bg } else { chip_bg }))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    click.dispatch(&ShellAction::ToggleVolumeDrawer);
                })
                .child(
                    canvas(
                        |b, _, cx| twilight_ui::audit::record("pb-volume".into(), vec![b], cx),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    ThemeIcon::new(if pb.muted || pb.volume <= 0.001 {
                        ThemeIconSlot::PlaybackMuted
                    } else {
                        ThemeIconSlot::PlaybackVolume
                    })
                    .size(px(icon_px))
                    .color(fg),
                );
            Some(crate::volume_dial::anchor(
                model,
                actions,
                interaction,
                size,
                button.into_any_element(),
            ))
        }
        PlayerBarControlId::Queue => {
            if is_empty && model.queue.queue_id.is_empty() {
                return None;
            }
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-queue",
                ThemeIconSlot::PlaybackQueue,
                icon_px,
                btn_box,
                model.queue.open,
                ink,
                accent,
                chip_bg,
                ShellAction::ToggleQueueDrawer,
                actions.clone(),
            ))
        }
        PlayerBarControlId::Hifi => {
            if is_empty {
                return None;
            }
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-hifi",
                ThemeIconSlot::PlaybackEqualizer,
                icon_px,
                btn_box,
                model.hifi.open,
                ink,
                accent,
                chip_bg,
                ShellAction::ToggleHifiPanel,
                actions.clone(),
            ))
        }
        PlayerBarControlId::Equalizer => {
            if is_empty {
                return None;
            }
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-eq",
                ThemeIconSlot::PlaybackEqualizer,
                icon_px,
                btn_box,
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::OpenEqualizer,
                actions.clone(),
            ))
        }
        PlayerBarControlId::DesktopLyrics => {
            let act = actions.clone();
            let active = pb.desktop_lyrics_on;
            let badge_color = if active {
                accent
            } else if is_standard {
                standard::control_color(
                    dark,
                    model.window.immersive,
                    custom_ink,
                    &ShellAction::ToggleDesktopLyrics,
                )
            } else {
                ink.opacity(0.76)
            };
            Some(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("pb-dlyrics".into(), b, cx)
                    })
                    .id("pb-dlyrics")
                    .role(gpui::Role::Button)
                    .aria_label(if is_en {
                        "Desktop Lyrics"
                    } else {
                        "桌面歌词"
                    })
                    .aria_toggled(active.into())
                    .focusable()
                    .tab_stop(true)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(btn_box))
                    .h(px(btn_box))
                    .flex_shrink_0()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if is_standard {
                            gpui::transparent_black().into()
                        } else {
                            chip_bg
                        })
                    })
                    .on_click(move |_ev, _w, cx| {
                        cx.stop_propagation();
                        act.dispatch(&ShellAction::ToggleDesktopLyrics);
                    })
                    .child(
                        div()
                            .text_size(px(if is_standard { 17. } else { 13.5 }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .child(if is_en { "Lyc" } else { "词" }),
                    )
                    .into_any_element(),
            )
        }
        PlayerBarControlId::MiniPlayer => {
            if is_empty {
                return None;
            }
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-mini",
                ThemeIconSlot::PlaybackMiniPlayer,
                icon_px,
                btn_box,
                false,
                ink,
                accent,
                chip_bg,
                ShellAction::OpenMiniPlayer,
                actions.clone(),
            ))
        }
        PlayerBarControlId::ExitPlayingPage => {
            if !model.window.immersive {
                return None;
            }
            Some(control_icon_button(
                is_standard,
                dark,
                model.window.immersive,
                custom_ink,
                locale,
                "pb-exit-playing",
                ThemeIconSlot::NavigationBack,
                icon_px,
                btn_box,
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

pub(crate) fn glass_params(
    model: &ShellViewModel,
    shape: PlayerBarMode,
    theme: Option<&twilight_ui::ActiveThemeState>,
) -> LiquidGlassSurfaceParams {
    let tone = if model.theme_mode == ThemeMode::Dark || model.window.immersive {
        MaterialTone::Dark
    } else {
        MaterialTone::Light
    };
    let material = model.player_bar_materials.as_ref()
        .map(|pair| &pair[usize::from(tone == MaterialTone::Dark)]);
    let standard = shape == PlayerBarMode::Standard;
    let mut params = twilight_ui::ActiveThemeState::chrome_glass_params(theme, tone, standard, material);
    if standard {
        params.variant = LiquidGlassVariant::PlayerBar;
    }
    params
}

/// Builds a GPUI canvas layer that renders `twilight_gpu_fx::LiquidGlassSurface` across the capsule bounds.
fn render_liquid_glass_backdrop(
    model: &ShellViewModel,
    shape: PlayerBarMode,
    radii: ShellCornerRadii,
    cached_surface: Option<Arc<LiquidGlassSurface>>,
    theme: Option<&twilight_ui::ActiveThemeState>,
) -> AnyElement {
    let surface = cached_surface.unwrap_or_else(|| {
        Arc::new(LiquidGlassSurface::new(glass_params(model, shape, theme)))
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

struct StreamTitleTooltip(String);

impl gpui::Render for StreamTitleTooltip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(rgb(0x0f172a))
            .border_1()
            .border_color(rgba(0xffffff28))
            .text_size(px(11.5))
            .text_color(rgb(0xf8fafc))
            .child(self.0.clone())
    }
}

pub fn player_bar_live_badge_label(pb: &crate::view_model::ShellPlaybackState) -> &'static str {
    player_bar_live_badge_label_for(twilight_core::AppLocale::ZhCn, pb)
}

pub fn player_bar_live_badge_label_for(
    locale: twilight_core::AppLocale,
    pb: &crate::view_model::ShellPlaybackState,
) -> &'static str {
    let is_en = locale == twilight_core::AppLocale::EnUs;
    if pb.is_buffering {
        if is_en { "Buffering" } else { "缓冲中" }
    } else if pb.is_radio
        || pb
            .track_id
            .as_deref()
            .is_some_and(|id| id.starts_with("radio:"))
    {
        if is_en { "Radio LIVE" } else { "电台 LIVE" }
    } else {
        "LIVE"
    }
}

pub fn player_bar_stream_subtitle(
    pb: &crate::view_model::ShellPlaybackState,
    mode: PlayerBarMode,
    is_empty: bool,
) -> Option<String> {
    if is_empty || !pb.is_live || mode == PlayerBarMode::Mini {
        return None;
    }
    pb.stream_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn player_bar_uses_waveform_rail(
    playback: &crate::view_model::ShellPlaybackState,
    id: &str,
) -> bool {
    !playback.is_live && !playback.waveform_peaks.is_empty() && id == "pb-standard-seek"
}

pub(crate) fn cancel_seek_drag(interaction: &ShellInteractionState) {
    *interaction
        .progress_dragging
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = false;
    interaction
        .progress_preview
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
}

fn seek_pointer_ratio(bounds: gpui::Bounds<gpui::Pixels>, x: f32) -> f32 {
    ((x - bounds.origin.x.as_f32()) / bounds.size.width.as_f32().max(1.0)).clamp(0., 1.)
}

pub(crate) fn move_seek_drag(
    interaction: &ShellInteractionState,
    enabled: bool,
    x: f32,
    actions: &ShellActions,
) -> bool {
    if !*interaction
        .progress_dragging
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    {
        return false;
    }
    if !enabled {
        cancel_seek_drag(interaction);
        return true;
    }
    if let Some(preview) = interaction
        .progress_preview
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        preview.ratio = seek_pointer_ratio(preview.bounds, x);
    } else if let Some(bounds) = *interaction
        .progress_track_bounds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    {
        actions.dispatch(&ShellAction::SeekRatio(seek_pointer_ratio(bounds, x)));
    }
    true
}

pub(crate) fn finish_seek_drag(
    interaction: &ShellInteractionState,
    enabled: bool,
    x: f32,
    actions: &ShellActions,
) -> bool {
    let dragging = std::mem::take(
        &mut *interaction
            .progress_dragging
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
    );
    let preview = interaction
        .progress_preview
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if dragging
        && enabled
        && let Some(preview) = preview
    {
        actions.dispatch(&ShellAction::SeekRatio(seek_pointer_ratio(
            preview.bounds,
            x,
        )));
    }
    dragging
}

fn should_ignore_seek_keystroke(modifiers: &gpui::Modifiers) -> bool {
    modifiers.control || modifiers.platform || modifiers.alt
}

#[allow(clippy::too_many_arguments)]
fn render_interactive_seek_rail(
    locale: twilight_core::AppLocale,
    playback: &crate::view_model::ShellPlaybackState,
    id: &'static str,
    full_width: bool,
    visual_height_px: f32,
    hit_height_px: f32,
    rounded: bool,
    progress_ratio: f32,
    track_bg: Hsla,
    fill_bg: gpui::Background,
    thumb_color: Option<Hsla>,
    waveform_colors: Option<(Hsla, Hsla)>,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    let enabled =
        !playback.is_live && playback.duration_sec.is_finite() && playback.duration_sec > 0.;
    if !enabled {
        cancel_seek_drag(interaction);
    }
    let duration = playback.duration_sec;
    let bounds_paint = interaction.progress_track_bounds.clone();
    let bounds_down = interaction.progress_track_bounds.clone();
    let drag_down = interaction.progress_dragging.clone();
    let act_down = actions.clone();
    let ratio = progress_ratio.clamp(0.0, 1.0);

    if id == "pb-standard-seek" {
        let preview = interaction.progress_preview.lock().unwrap().is_some();
        return standard_seek::StandardSeek {
            locale,live:playback.is_live,duration,
            value:if preview { f64::from(ratio)*duration }else{playback.position_sec},
            ratio,hit_height:hit_height_px,full_width,track:track_bg,fill:fill_bg,
            wave_ink:waveform_colors.map_or(track_bg, |(ink,_)|ink),
            peaks:if player_bar_uses_waveform_rail(playback,id){playback.waveform_peaks.clone()}else{Vec::new()},
            actions:actions.clone(),interaction:interaction.clone(),
        }.into_any_element();
    }

    // Mini and compact use the flat native range, which updates on input.
    let fill = standard_seek::ProgressFill{key:format!("{id}-fill"),ratio,immediate:false,
        rounded,background:fill_bg,standard:false};
    let track = div().w_full().h(px(visual_height_px)).overflow_hidden().bg(track_bg)
        .when(rounded,|d|d.rounded_full()).child(fill);
    let track_stage = div().relative().w_full().h(px(visual_height_px)).child(track)
        .when_some(thumb_color, |this, thumb| {
            let (width,height)=(10.,4.5);
            this.child(div().absolute().top(px((visual_height_px-height)*0.5)).left(gpui::relative(ratio))
                .ml(px(-width*ratio)).w(px(width)).h(px(height)).rounded_full().bg(thumb))
        });
    let mut wrap = div()
        .id(id)
        .relative()
        .flex()
        .h(px(hit_height_px))
        .role(gpui::Role::Slider)
        .aria_label(match locale {
            twilight_core::AppLocale::EnUs => "Playback progress",
            twilight_core::AppLocale::ZhCn => "播放进度",
        })
        .aria_disabled(!enabled)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(if duration.is_finite() {
            duration.max(0.)
        } else {
            0.
        })
        .aria_numeric_value(if playback.is_live {
            0.
        } else {
            f64::from(ratio) * duration
        })
        .aria_value(if playback.is_live {
            "LIVE".into()
        } else {
            format!(
                "{} / {}",
                format_mm_ss(f64::from(ratio) * duration),
                format_mm_ss(duration)
            )
        })
        .when(enabled, |s| {
            s.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.border_1().border_color(gpui::rgb(0x508cff)))
        });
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
            move |bounds, _w, cx| {
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    twilight_ui::audit::record(id.into(), vec![bounds], cx);
                }
                *bounds_paint.lock().unwrap_or_else(|e| e.into_inner()) = Some(bounds);
            },
            |_bounds, _p, _w, _cx| {},
        )
        .absolute()
        .inset_0(),
    )
    .when(enabled, |rail| {
        rail.on_mouse_down(MouseButton::Left, move |ev, _w, _cx| {
            *drag_down.lock().unwrap_or_else(|e| e.into_inner()) = true;
            if let Some(b) = *bounds_down.lock().unwrap_or_else(|e| e.into_inner()) {
                let width = b.size.width.as_f32().max(1.0);
                let click_ratio =
                    ((ev.position.x.as_f32() - b.origin.x.as_f32()) / width).clamp(0.0, 1.0);
                act_down.dispatch(&ShellAction::SeekRatio(click_ratio));
            }
        })
        .on_key_down({
            let act = actions.clone();
            move |ev, _, cx| {
                if should_ignore_seek_keystroke(&ev.keystroke.modifiers) {
                    return;
                }
                let key=ev.keystroke.key.as_str();
                if let Some(next)=standard_seek::next_range_value(f64::from(ratio),1.,0.0005,key) {
                    act.dispatch(&ShellAction::SeekRatio(next as f32));
                }
                if matches!(key,"left"|"down"|"right"|"up"|"home"|"end"|"pageup"|"pagedown"){cx.stop_propagation();}
            }
        })
    })
    .when(id == "pb-mini-seek", |rail| {
        rail.pr(px(82.0)).child(
            div()
                .id("pb-mini-time")
                .absolute()
                .right(px(12.0))
                .h_full()
                .flex()
                .items_center()
                .text_size(px(9.0))
                .text_color(waveform_colors.map_or(track_bg, |(_, muted)| muted))
                .whitespace_nowrap()
                .child(if playback.is_live {
                    "LIVE".to_owned()
                } else {
                    format!(
                        "{} / {}",
                        format_mm_ss(playback.position_sec),
                        format_mm_ss(duration)
                    )
                }),
        )
    })
    .child(track_stage)
    .into_any_element()
}

#[derive(IntoElement)]
struct PlayerBarCastTrigger {
    locale: twilight_core::AppLocale,
    dark: bool,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    chip_bg: Hsla,
}

impl RenderOnce for PlayerBarCastTrigger {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let Some(bridge) = cx.try_global::<CastDeckBridge>().cloned() else {
            if is_cast_popover_open(cx) {
                cx.set_global(CastPopoverOpen(false));
            }
            return div().into_any_element();
        };
        if !bridge.can_cast && bridge.target_name.is_none() && bridge.devices.is_empty() {
            if is_cast_popover_open(cx) {
                cx.set_global(CastPopoverOpen(false));
            }
            return div().into_any_element();
        }

        let open_state = window.use_keyed_state("pb-cast-popover-open", cx, |_, _| false);
        let is_open = *open_state.read(cx);
        if is_cast_popover_open(cx) != is_open {
            cx.set_global(CastPopoverOpen(is_open));
        }
        let trigger_bounds = window
            .use_keyed_state("pb-cast-trigger-bounds", cx, |_, _| {
                Arc::new(std::sync::Mutex::new(None::<gpui::Bounds<gpui::Pixels>>))
            })
            .read(cx)
            .clone();
        let trigger_bounds_paint = trigger_bounds.clone();
        let trigger_bounds_out = trigger_bounds;
        let active_target = bridge.target_name.clone();
        let is_casting = active_target.is_some();

        let solid_dark = self.dark;
        let fg = if is_casting || is_open {
            self.accent
        } else if solid_dark {
            rgba(0xcbd5e1d1).into()
        } else {
            self.ink.opacity(0.76)
        };
        let bg = if is_casting || is_open {
            self.accent.opacity(0.14)
        } else {
            rgba(0x00000000).into()
        };
        let hover_bg = if is_casting || is_open {
            self.accent.opacity(0.20)
        } else {
            self.chip_bg
        };
        let border_col = if self.dark {
            rgba(0xffffff1a).into()
        } else {
            rgba(0x0f172a18).into()
        };
        let well_bg = if self.dark {
            rgba(0xffffff0a).into()
        } else {
            rgba(0x0f172a08).into()
        };

        let is_en = self.locale == twilight_core::AppLocale::EnUs;
        let toggle_state = open_state.clone();
        let refresh_bridge = bridge.clone();
        let pill = div()
            .id("pb-cast-trigger")
            .role(gpui::Role::Button)
            .aria_label(active_target.as_ref().map_or_else(
                || {
                    if is_en {
                        "Cast to device"
                    } else {
                        "投送到设备"
                    }
                    .to_owned()
                },
                |name| {
                    if is_en {
                        format!("Casting to {name}")
                    } else {
                        format!("正在投送到 {name}")
                    }
                },
            ))
            .focusable()
            .tab_stop(true)
            .focus_visible(move |s| s.border_2().border_color(self.accent))
            .aria_expanded(is_open)
            .relative()
            .size(px(30.0))
            .justify_center()
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(if is_casting {
                self.accent.opacity(0.32)
            } else {
                rgba(0x00000000).into()
            })
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_, win, cx| {
                cx.stop_propagation();
                let next = !*toggle_state.read(cx);
                toggle_state.update(cx, |slot, _| *slot = next);
                cx.set_global(CastPopoverOpen(next));
                if next && refresh_bridge.devices.is_empty() && !refresh_bridge.busy {
                    refresh_bridge.dispatch(CastDeckAction::Refresh, cx);
                }
                win.refresh();
            })
            .child(
                canvas(
                    move |b, _, cx| {
                        *trigger_bounds_paint
                            .lock()
                            .unwrap_or_else(|e| e.into_inner()) = Some(b);
                        twilight_ui::audit::record("pb-cast-trigger".into(), vec![b], cx);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(ui_svg_icon(SVG_CAST_BROADCAST, px(15.0), fg));

        // The full device name belongs in the popover. The bar must leave its time
        // readout and transport controls unobstructed regardless of receiver name.
        let mut anchor = div()
            .id("pb-cast-anchor")
            .relative()
            .flex_shrink_0()
            .child(pill);

        if is_open {
            let dismiss_state = open_state.clone();
            let refresh_btn_bridge = bridge.clone();
            let stop_btn_bridge = bridge.clone();
            let can_cast = bridge.can_cast;
            let busy = bridge.busy;

            let mut pop_body = div().flex().flex_col().w(px(304.0)).gap(px(10.0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.ink)
                                    .truncate()
                                    .child(active_target.clone().unwrap_or_else(|| {
                                        if is_en { "Not casting" } else { "未投送" }.to_string()
                                    })),
                            )
                            .child(div().text_size(px(11.0)).text_color(self.muted).child(
                                if can_cast {
                                    if is_en {
                                        "Current track can be cast"
                                    } else {
                                        "当前曲目可投送"
                                    }
                                } else if is_en {
                                    "Current track cannot be cast"
                                } else {
                                    "当前曲目不可投送"
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child({
                                let mut btn = div()
                                    .id("pb-cast-refresh")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(border_col)
                                    .bg(well_bg)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(self.ink)
                                    .child(if busy {
                                        if is_en {
                                            "Searching…"
                                        } else {
                                            "搜索中…"
                                        }
                                    } else if is_en {
                                        "Refresh"
                                    } else {
                                        "刷新"
                                    });
                                if busy {
                                    btn = btn.opacity(0.55);
                                } else {
                                    btn = btn
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(self.chip_bg))
                                        .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                                            cx.stop_propagation();
                                            refresh_btn_bridge
                                                .dispatch(CastDeckAction::Refresh, cx);
                                        });
                                }
                                btn
                            })
                            .when(is_casting, |row| {
                                let mut stop = div()
                                    .id("pb-cast-stop")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(border_col)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(self.ink)
                                    .child(if is_en { "Stop" } else { "停止" });
                                if busy {
                                    stop = stop.opacity(0.55);
                                } else {
                                    stop = stop
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(self.chip_bg))
                                        .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                                            cx.stop_propagation();
                                            stop_btn_bridge.dispatch(CastDeckAction::Stop, cx);
                                        });
                                }
                                row.child(stop)
                            }),
                    ),
            );

            if busy {
                pop_body = pop_body.child(div().text_size(px(11.5)).text_color(self.muted).child(
                    if is_en {
                        "Searching for devices…"
                    } else {
                        "正在搜索设备…"
                    },
                ));
            } else if bridge.devices.is_empty() {
                pop_body = pop_body.child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(self.muted)
                        .child(if is_en {
                            "No cast devices found (DLNA / Chromecast). Make sure the device is online and remote control is enabled."
                        } else {
                            "未发现投送设备（DLNA / Chromecast）。请确认设备在线且本机已开启远程控制服务。"
                        }),
                );
            } else {
                let mut list = div()
                    .id("pb-cast-device-list")
                    .max_h(px(210.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.0));
                for (idx, dev) in bridge.devices.iter().enumerate() {
                    let usn = dev.usn.clone();
                    let dev_bridge = bridge.clone();
                    let meta = dev.meta_label().to_string();
                    let dev_active = dev.active;
                    let disabled = busy || !can_cast;
                    let mut row = div()
                        .id(("pb-cast-dev", idx))
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(11.0))
                        .border_1()
                        .border_color(if dev_active {
                            self.accent.opacity(0.45)
                        } else {
                            border_col
                        })
                        .bg(if dev_active {
                            self.accent.opacity(0.12)
                        } else {
                            well_bg
                        })
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(ui_svg_icon(
                            SVG_CAST_BROADCAST,
                            px(14.0),
                            if dev_active { self.accent } else { self.muted },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(self.ink)
                                .child(dev.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_family("Twilight Deck Mono")
                                .text_color(if dev_active { self.accent } else { self.muted })
                                .child(meta),
                        );
                    if disabled {
                        row = row.opacity(0.55);
                    } else {
                        row = row
                            .cursor_pointer()
                            .hover(move |s| s.border_color(self.accent.opacity(0.55)))
                            .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                                cx.stop_propagation();
                                dev_bridge.dispatch(CastDeckAction::CastTo(usn.clone()), cx);
                            });
                    }
                    list = list.child(row);
                }
                pop_body = pop_body.child(list);
            }

            if let Some(err) = bridge.error {
                pop_body = pop_body.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(rgb(0xef4444).opacity(0.14))
                        .border_1()
                        .border_color(rgb(0xef4444).opacity(0.35))
                        .text_size(px(11.0))
                        .text_color(rgb(0xf87171))
                        .child(err),
                );
            }

            anchor = anchor.child(
                div().absolute().top_0().right_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomRight)
                            .offset(point(px(0.0), px(-12.0)))
                            .snap_to_window()
                            .child(
                                div()
                                    .on_children_prepainted(|b, _, cx| {
                                        twilight_ui::audit::record(
                                            "cast-device-popover".into(),
                                            b,
                                            cx,
                                        )
                                    })
                                    .id("pb-cast-popover-wrap")
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_mouse_down_out(move |ev, win, cx| {
                                        let cur_bounds =
                                            trigger_bounds_out.lock().ok().and_then(|g| *g);
                                        if !should_dismiss_cast_popover_on_mouse_down_out(
                                            cur_bounds,
                                            ev.position,
                                        ) {
                                            return;
                                        }
                                        dismiss_state.update(cx, |slot, _| *slot = false);
                                        cx.set_global(CastPopoverOpen(false));
                                        win.refresh();
                                    })
                                    .child(
                                        PopoverSurface::new("pb-cast-popover")
                                            .corner_radius(px(14.0))
                                            .padding(px(14.0))
                                            .child(pop_body),
                                    ),
                            ),
                    )
                    .with_priority(3),
                ),
            );
        }

        anchor.into_any_element()
    }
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
    render_player_bar_interactive_with_theme(
        model,
        geometry,
        liquid_surface,
        actions,
        interaction,
        None,
    )
}

pub(crate) fn render_player_bar_interactive_with_theme(
    model: &ShellViewModel,
    geometry: &PlayerBarGeometry,
    liquid_surface: Option<Arc<LiquidGlassSurface>>,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
    theme: Option<&twilight_ui::ActiveThemeState>,
) -> AnyElement {
    if geometry.presentation.hidden || !model.window.has_player_bar {
        cancel_seek_drag(interaction);
        return div().w(px(0.0)).h(px(0.0)).into_any_element();
    }

    let owner = (
        model.playback.track_id.clone(),
        model.queue.selected_entry_id.clone(),
        geometry.presentation.mode,
    );
    {
        let mut previous = interaction
            .progress_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if previous.as_ref() != Some(&owner) {
            cancel_seek_drag(interaction);
        }
        *previous = Some(owner);
    }
    if model.playback.is_live
        || !model.playback.duration_sec.is_finite()
        || model.playback.duration_sec <= 0.
    {
        cancel_seek_drag(interaction);
    }

    let idle =
        model.playback.track_id.is_none() && geometry.presentation.mode == PlayerBarMode::Standard;
    let mut regions = if idle {
        idle_standard_regions(!model.queue.queue_id.is_empty())
    } else {
        normalize_player_bar_regions(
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
        )
    };
    if geometry.presentation.mode == PlayerBarMode::Mini {
        // Electron's mini rail CSS assigns these right-hand controls explicit order.
        regions.right.sort_by_key(|control| match control {
            PlayerBarControlId::PlayMode => 1,
            PlayerBarControlId::Queue => 2,
            PlayerBarControlId::Hifi => 3,
            PlayerBarControlId::Volume => 4,
            PlayerBarControlId::ExitPlayingPage => 5,
            _ => 0,
        });
    }
    let (mut bg, mut ink, mut muted, mut accent, mut chip_bg) =
        bar_palette(model, geometry.presentation.mode);
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let is_standard = geometry.presentation.mode == PlayerBarMode::Standard;
    let use_gpu_glass = uses_liquid_glass(model, geometry.presentation.mode);
    let floating = use_gpu_glass && is_standard;
    let glass_dark = dark || theme.is_some_and(|t| t.liquid_glass.over_light);
    let custom_colors = theme
        .filter(|_| is_standard && model.window.immersive)
        .and_then(custom_player_colors);
    let mut custom_ink = custom_colors.map(|(_, text, _)| text);
    let mini = geometry.presentation.mode == PlayerBarMode::Mini;
    let mut mini_track = chip_bg;
    let mut mini_fill: gpui::Background = accent.into();
    if is_standard {
        bg = if dark {
            rgba(0x101113b8).into()
        } else {
            rgba(0xfafbfdcc).into()
        };
        ink = if dark {
            rgb(0xf7f7f2).into()
        } else {
            rgb(0x0f172a).into()
        };
        muted = if model.window.immersive {
            rgba(0xffffff80).into()
        } else if dark {
            rgba(0x94a3b8d1).into()
        } else {
            rgb(0x999999).into()
        };
        if floating {
            ink = rgb(if glass_dark { 0xffffff } else { 0x171719 }).into();
            muted = ink.opacity(if glass_dark { 0.91 } else { 0.96 });
            chip_bg = ink.opacity(if glass_dark { 0.14 } else { 0.09 });
            custom_ink = Some(ink);
        } else if let Some((surface, text, secondary)) = custom_colors {
            bg = surface.opacity(0.72);
            ink = text;
            muted = secondary;
            chip_bg = text.opacity(0.14);
        }
    }
    if mini {
        let card = theme.map_or_else(
            || rgb(if dark { 0x181818 } else { 0xffffff }).into(),
            |t| t.tokens.color("surface.card"),
        );
        let mix = |a: Hsla, b: Hsla, amount: f32| -> Hsla {
            let a: gpui::Rgba = a.into();
            let b: gpui::Rgba = b.into();
            let alpha = a.a * (1. - amount) + b.a * amount;
            let blend = |left: f32, right: f32| {
                (left * a.a * (1. - amount) + right * b.a * amount) / alpha.max(f32::EPSILON)
            };
            gpui::Rgba {
                r: blend(a.r, b.r),
                g: blend(a.g, b.g),
                b: blend(a.b, b.b),
                a: alpha,
            }
            .into()
        };
        bg = if dark {
            mix(card, rgb(0xffffff).into(), 0.05)
        } else {
            card
        };
        ink = theme.map_or(ink, |t| t.tokens.color("shell.control.text"));
        muted = ink.opacity(0.58);
        accent = theme.map_or_else(
            || rgb(0x2563eb).into(),
            |t| t.tokens.color("color.primary.500"),
        );
        mini_track = if dark {
            mix(rgba(0xffffff24).into(), accent, 0.30)
        } else {
            accent.opacity(0.24)
        };
        mini_fill = accent.into();
        if let Some(theme) = theme {
            let overrides = twilight_theme::explicit_playback_color_variables(
                theme.tone,
                theme.user_profile.as_ref(),
            );
            if let Some(raw) = overrides.get("--te-player-bar-progress-track")
                && let Some(color) = twilight_ui::parse_css_color(raw)
            {
                mini_track = color;
            }
            if let Some(raw) = overrides.get("--te-player-bar-progress-fill") {
                if let Some(color) = twilight_ui::parse_css_color(raw) {
                    mini_fill = color.into();
                } else if let Some(gradient) = twilight_ui::theme_cx::parse_css_gradient(raw) {
                    mini_fill = gradient.to_gpui_background();
                }
            }
        }
    }

    let compact = geometry.presentation.mode == PlayerBarMode::Compact;
    let mut left_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(if is_standard && model.window.width <= 640. {
            8.
        } else {
            12.
        }))
        .min_w(px(0.0))
        .overflow_hidden();
    if is_standard || compact {
        left_row = left_row.flex_1();
    }
    for &c in &regions.left {
        if let Some(el) = render_player_control(
            c,
            geometry,
            model,
            ink,
            muted,
            accent,
            chip_bg,
            custom_ink,
            actions,
            interaction,
        ) {
            left_row = left_row.child(el);
        }
    }

    let mut center_col = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .min_w(px(0.0))
        .gap(px(0.0));
    if is_standard {
        // Equivalent to minmax(0,1fr) minmax(220px,1.8fr) minmax(max-content,1fr):
        // zero bases share remaining space after the center/right minimums freeze.
        center_col = center_col.flex_1().min_w(px(220.)).relative().top(px(1.));
        center_col.style().flex_grow = Some(1.8);
    } else if compact {
        center_col = center_col.flex_shrink_0();
    } else {
        center_col = center_col.flex_1();
    }

    let mut center_btns =
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if compact { 10. } else { 8. }));
    for &c in &regions.center {
        if let Some(el) = render_player_control(
            c,
            geometry,
            model,
            ink,
            muted,
            accent,
            chip_bg,
            custom_ink,
            actions,
            interaction,
        ) {
            center_btns = center_btns.child(el);
        }
    }
    center_col = if geometry.presentation.mode != PlayerBarMode::Mini
        && let Some(track) = &model.playback.track_id
    {
        center_col.child(resume::PlayerResume {
            locale: model.locale,
            track: track.clone(),
            accent,
            compact,
            glass: floating,
            controls: center_btns.into_any_element(),
        })
    } else {
        center_col.child(center_btns)
    };

    let progress_ratio = if let Some(preview) = *interaction
        .progress_preview
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    {
        preview.ratio
    } else if model.playback.is_live {
        1.
    } else {
        progress_ratio(model.playback.position_sec, model.playback.duration_sec)
    };

    let standard_fill: gpui::Background = if floating {
        ink.opacity(0.88).into()
    } else if model.theme_mode == ThemeMode::Dark {
        linear_gradient(
            90.0,
            linear_color_stop(rgba(0xffffffb8), 0.0),
            linear_color_stop(rgba(0xffffffe0), 1.0),
        )
    } else {
        linear_gradient(
            90.0,
            linear_color_stop(rgb(0x2563eb), 0.0),
            linear_color_stop(rgb(0x0d9488), 1.0),
        )
    };
    let is_dragging_seek = *interaction
        .progress_dragging
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    if is_standard {
        let time_characters = if model.playback.is_live {
            4
        } else {
            format_mm_ss(model.playback.duration_sec).len().max(4)
        };
        let mut bar_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if model.window.width <= 900. { 6. } else { 10. }))
            .w_full()
            .h(px(22.15))
            .relative()
            .top(px(3.))
            .child(standard::TimeLabel {
                id: "pb-standard-current-time",
                text: if model.playback.is_live {
                    "LIVE".into()
                } else {
                    format_mm_ss(f64::from(progress_ratio) * model.playback.duration_sec)
                },
                characters: time_characters,
                color: muted,
            })
            .child(if idle {
                div()
                    .id("pb-standard-seek")
                    .flex_1()
                    .h(px(3.))
                    .rounded_full()
                    .bg(if floating {
                        ink.opacity(0.20).into()
                    } else if dark {
                        rgba(0xffffff25)
                    } else {
                        rgba(0x2563eb26)
                    })
                    .into_any_element()
            } else {
                render_interactive_seek_rail(
                    model.locale,
                    &model.playback,
                    "pb-standard-seek",
                    false,
                    if is_dragging_seek { 7. } else { 3. },
                    22.,
                    true,
                    progress_ratio,
                    if floating {
                        ink.opacity(if glass_dark { 0.26 } else { 0.20 })
                    } else if model.theme_mode == ThemeMode::Dark {
                        rgba(0xffffff24).into()
                    } else {
                        rgba(0x2563eb29).into()
                    },
                    standard_fill,
                    None,
                    Some((ink.opacity(0.82), ink.opacity(0.24))),
                    actions,
                    interaction,
                )
            })
            .child(standard::TimeLabel {
                id: "pb-standard-total-time",
                text: if model.playback.is_live {
                    "LIVE".into()
                } else {
                    format_mm_ss(model.playback.duration_sec)
                },
                characters: time_characters,
                color: muted,
            });
        if model.playback.attached_lyric_mode {
            if let Some(line) = &model.playback.attached_lyric_line {
                bar_row = bar_row.child(
                    div()
                        .ml(px(6.0))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.0))
                        .text_color(ink.opacity(0.85))
                        .child(line.clone()),
                );
            }
        }
        center_col = center_col.child(bar_row);
    } else if geometry.presentation.mode == PlayerBarMode::Mini {
        center_col = center_col.child(render_interactive_seek_rail(
            model.locale,
            &model.playback,
            "pb-mini-seek",
            true,
            2.0,
            24.0,
            true,
            progress_ratio,
            mini_track,
            mini_fill,
            None,
            Some((ink.opacity(0.82), ink.opacity(0.58))),
            actions,
            interaction,
        ));
    }

    let mut right_row = div().flex().flex_row().items_center().justify_end().gap(px(
        if geometry.presentation.mode == PlayerBarMode::Mini {
            2.
        } else if compact {
            6.
        } else {
            4.
        },
    ));
    if is_standard || compact {
        right_row = right_row.flex_1();
    }
    if floating {
        // Center the last 32px control in the rounded end (10px frame + 10px inset)
        // without changing the flex widths or moving the transport.
        right_row = right_row.relative().right(px(10.));
    }
    if geometry.presentation.mode == PlayerBarMode::Compact {
        right_row = right_row.child(PlayerBarCastTrigger {
            locale: model.locale,
            dark,
            ink,
            muted,
            accent,
            chip_bg,
        });
    }
    if compact {
        right_row = right_row.min_w(px(0.));
    }
    for &c in &regions.right {
        if let Some(el) = render_player_control(
            c,
            geometry,
            model,
            ink,
            muted,
            accent,
            chip_bg,
            custom_ink,
            actions,
            interaction,
        ) {
            right_row = right_row.child(el);
        }
    }

    use twilight_theme::{ComponentMaterialColorSource as Source, ComponentMaterialMode as Mode};
    let material = model
        .player_bar_materials
        .as_ref()
        .map(|v| &v[usize::from(dark)]);
    let mode = material.map_or(Mode::Theme, |v| v.mode);
    // The compact spectrum stands on the playing page itself: a material behind it would be a
    // solid block across the page, so everything below only backs the controls.
    let stage = geometry.visualizer_stage_height_px;
    let pigment = material
        .filter(|m| m.color_source == Source::Custom)
        .and_then(|m| twilight_ui::parse_css_color(&m.color))
        // With the spectrum the bar itself is clear; as a tint that would come out pure black.
        .unwrap_or(if stage > 0. { COMPACT_DARK_SURFACE.into() } else { bg });
    let standard_blur = is_standard && mode == Mode::Theme && !use_gpu_glass;
    let mut bar = div()
        .id("player-bar")
        .when(is_standard, |d| d.child(canvas(move |_, _, cx| {
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let bytes = |c: Hsla| { let c: gpui::Rgba = c.into(); [c.r,c.g,c.b,c.a].map(|v| (v*255.).round() as u8) };
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("standard-bar-colors".into(), serde_json::json!({"background":bytes(bg),"ink":bytes(ink),"muted":bytes(muted),"custom":custom_ink.is_some()}).to_string());
            }
        }, |_, _, _, _| {}).absolute().inset_0()))
        .when(is_standard, |d| {
            d.font_features(standard::font_features(false))
        })
        .occlude()
        .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
            cx.stop_propagation();
        })
        .on_mouse_move({
            let seek_enabled = !model.playback.is_live
                && model.playback.duration_sec.is_finite()
                && model.playback.duration_sec > 0.;
            let seek = interaction.clone();
            let act = actions.clone();
            move |ev, w, cx| {
                if move_seek_drag(&seek, seek_enabled, ev.position.x.as_f32(), &act) {
                    w.refresh();
                    cx.stop_propagation();
                }
            }
        })
        .on_mouse_up(MouseButton::Left, {
            let seek = interaction.clone();
            let act = actions.clone();
            let enabled = !model.playback.is_live
                && model.playback.duration_sec.is_finite()
                && model.playback.duration_sec > 0.;
            move |ev, w, _cx| {
                if finish_seek_drag(&seek, enabled, ev.position.x.as_f32(), &act) {
                    w.refresh();
                }
            }
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(geometry.bounds.width))
        .h(px(geometry.bounds.height))
        .overflow_hidden()
        .bg(if use_gpu_glass || mode == Mode::Frosted || standard_blur {
            rgba(0x00000000).into()
        } else if mode == Mode::Solid {
            solid_bar_background(pigment, stage)
        } else if idle && dark {
            rgb(0x121315).into()
        } else {
            bg
        });
    let mut standard_shadows = None;
    if is_standard {
        let shadow_dark = if custom_colors.is_some() {
            model.theme_mode == ThemeMode::Dark
        } else {
            dark
        };
        standard_shadows = Some(vec![
            gpui::BoxShadow {
                color: if shadow_dark {
                    rgba(0x0000004d)
                } else {
                    rgba(0x0f172a1a)
                }
                .into(),
                offset: gpui::point(px(0.0), px(2.0)),
                blur_radius: px(2.5),
                spread_radius: px(0.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: if shadow_dark {
                    rgba(0x0000005c)
                } else {
                    rgba(0x0f172a24)
                }
                .into(),
                offset: gpui::point(px(0.0), px(12.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ]);
    }

    bar.style().corner_radii = geometry.corner_radii.to_gpui_refinement();

    let mut backing = div()
        .absolute()
        .top(px(stage))
        .left_0()
        .right_0()
        .bottom_0()
        .when(stage > 0. && mode == Mode::Solid, |d| {
            d.bg(Hsla { a: 1., ..pigment })
        });
    if standard_blur {
        backing = backing
            .child(
                twilight_ui::BackdropBlur::new("player-bar-standard-blur", px(24.))
                    .rounded_filter(px(geometry.corner_radii.top_left), 1.24),
            )
            .child(standard::rounded_tint(bg, geometry.corner_radii));
    } else if use_gpu_glass {
        backing = backing.child(render_liquid_glass_backdrop(
            model,
            geometry.presentation.mode,
            geometry.corner_radii,
            liquid_surface,
            theme,
        ));
        if floating && mode == Mode::Theme && glass_dark {
            let on_wallpaper = theme.is_some_and(|t| t.runtime.data_attributes
                .get("data-te-liquid-glass-source").is_some_and(|source| source == "image"));
            if on_wallpaper || twilight_ui::nova::sheet() < 0.95 {
                backing = backing.child(standard::rounded_tint(rgba(0x090a0f30).into(), geometry.corner_radii));
            }
        }
    } else if mode == Mode::Frosted
        && let Some(m) = material
    {
        backing = backing
            .child(
                twilight_ui::BackdropBlur::new("player-bar-material-blur", px(m.blur as f32))
                    .rounded_filter(
                        px(geometry.corner_radii.top_left),
                        m.saturation as f32 / 100.,
                    ),
            )
            .child(standard::rounded_tint(
                Hsla {
                    a: (m.opacity / 100.) as f32,
                    ..pigment
                },
                geometry.corner_radii,
            ));
    }

    backing = backing.child(twilight_ui::appearance_skin::AppearanceSkin::new(
        twilight_theme::AppearanceLayerScope::PlayerBar,
    ));
    // The decoration is a child of PlayerBar, above its material and below its
    // controls. Painting it in the shell underneath the bar hides the entire layer.
    if theme.is_some_and(|theme| {
        !theme
            .workshop_layers_for(twilight_theme::WorkshopSurface::Player)
            .is_empty()
    }) {
        let mut decoration = twilight_ui::workshop_decoration::WorkshopDecoration::new(
            twilight_theme::WorkshopSurface::Player,
            geometry.bounds.width,
            geometry.bounds.height - stage,
        );
        decoration.state.listening = model.playback.is_playing;
        backing = backing.child(decoration);
    }
    bar = bar.child(backing);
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
        let ink = accent.opacity(if model.playback.is_playing { 0.68 } else { 0.30 });
        // One layout box for the strip. The bars never overlap, so they can share a layer.
        bar = bar.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    // Equal flex widths, with 1px between bars and at either end.
                    let pitch = (bounds.size.width.as_f32() - 1.) / bands.len() as f32;
                    let width = pitch - 1.;
                    if width <= 0. {
                        return;
                    }
                    let bottom = bounds.bottom() - px(3.);
                    window.paint_layer(|window| {
                        for (index, level) in bands.into_iter().enumerate() {
                            let height = (44. * level.max(0.07)).clamp(3., 44.);
                            let x = bounds.origin.x + px(1. + index as f32 * pitch);
                            let rect = gpui::Bounds::new(
                                point(x, bottom - px(height)),
                                gpui::size(px(width), px(height)),
                            );
                            window.paint_quad(
                                gpui::fill(rect, ink).corner_radii(px(width.min(height) * 0.5)),
                            );
                        }
                    });
                },
            )
            .w_full()
            .h(px(geometry.visualizer_stage_height_px)),
        );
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
            .child(
                shell_css::surface(
                    left_row.on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("pb-left".into(), b, cx)
                    }),
                    "div",
                    &["player-left"],
                    PLAYER,
                )
                .css_attribute("data-te-playbar-region", "left"),
            )
            .child(
                shell_css::surface(
                    center_col.on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("pb-center".into(), b, cx)
                    }),
                    "div",
                    &["player-center"],
                    PLAYER,
                )
                .css_attribute("data-te-playbar-region", "center"),
            )
            .child(
                shell_css::surface(
                    right_row.on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("pb-right".into(), b, cx)
                    }),
                    "div",
                    &["player-right"],
                    PLAYER,
                )
                .css_attribute("data-te-playbar-region", "right"),
            ),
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
                    model.locale,
                    &model.playback,
                    "pb-compact-seek",
                    true,
                    COMPACT_PROGRESS_LINE_HEIGHT_PX,
                    COMPACT_PROGRESS_HIT_HEIGHT_PX,
                    false,
                    progress_ratio,
                    accent.opacity(0.22),
                    accent.into(),
                    None,
                    None,
                    actions,
                    interaction,
                )),
        );
    }

    let mut classes = vec!["player-bar"];
    if model.liquid_glass_chrome {
        classes.push("player-bar-glass");
    }
    if use_gpu_glass {
        classes.push("player-bar-liquid");
    }
    if mini {
        classes.push("player-bar-mini");
    }
    if compact {
        classes.push("player-bar-compact");
    }
    if compact && geometry.visualizer_stage_height_px > 0. {
        classes.push("player-bar-compact-visualizer");
    }
    let rendered = shell_css::surface(bar, "div", &classes, PLAYER).into_any_element();
    if let Some(shadows) = standard_shadows {
        // The cutout never paints inside the bar. Draw it after the bar so its
        // backdrop filter samples the page without sampling its own shadow.
        div()
            .relative()
            .w(px(geometry.bounds.width))
            .h(px(geometry.bounds.height))
            .child(rendered)
            .child(standard::outset_shadow(shadows, geometry.corner_radii))
            .into_any_element()
    } else {
        rendered
    }
}

#[cfg(test)]
mod idle_player_tests {
    use super::{PlayerBarControlId::*, idle_standard_regions};

    #[test]
    fn hide_slide_reverses_from_the_visible_position_and_off_settles_immediately() {
        let mut s = super::BarSlide::default();
        assert_eq!(s.step(1., 3, 160), 0.);
        let middle = s.step(1., 40, 160);
        assert!(middle > 0. && middle < 1.);
        assert_eq!(s.step(0., 1, 160), middle);
        assert!(s.step(0., 35, 160) < middle);
        assert_eq!(s.step(0., 160, 160), 0.);
        assert!(!s.in_flight());
        assert_eq!(s.step(1., 0, 0), 1.);
    }
    #[test]
    fn idle_controls_keep_existing_queue_access_separate_from_transport() {
        let idle = idle_standard_regions(false);
        assert_eq!(idle.left, [Cover, TrackInfo]);
        assert_eq!(idle.center, [Transport]);
        assert_eq!(idle.right, [PlayMode, Volume, DesktopLyrics]);
        assert_eq!(
            idle_standard_regions(true).right,
            [PlayMode, Volume, Queue, DesktopLyrics]
        );
    }

    #[test]
    fn sequential_play_mode_renders_non_none_pb_mode_and_hifi_tools_bridge_defaults() {
        let mut model = super::ShellViewModel::default();
        model.playback.track_id = Some("trk-1".into());
        model.playback.play_mode = super::PlayModeKind::Sequential;
        model.playback.duration_sec = 120.0;
        let geom = super::resolve_player_bar_geometry(&model);
        let actions = super::ShellActions::default();
        let el = super::render_player_control(
            super::PlayerBarControlId::PlayMode,
            &geom,
            &model,
            gpui::rgb(0xffffff).into(),
            gpui::rgb(0x888888).into(),
            gpui::rgb(0x3b82f6).into(),
            gpui::rgba(0xffffff12).into(),
            None,
            &actions,
            &Default::default(),
        );
        assert!(
            el.is_some(),
            "PlayModeKind::Sequential must render an active pb-mode element"
        );
        let bridge = super::HifiToolsBridge::default();
        assert_eq!(
            bridge.ab_loop.mode,
            twilight_core::playback::AbLoopMode::Off
        );
        assert!(bridge.bookmarks.items.is_empty());

        let chromecast = super::CastDeckDevice {
            usn: "cc-1".into(),
            name: "Living Room TV".into(),
            protocol: "chromecast".into(),
            manufacturer: "Google".into(),
            model_name: "Chromecast".into(),
            active: true,
        };
        assert_eq!(chromecast.meta_label(), "Chromecast");

        let dlna_mfg = super::CastDeckDevice {
            usn: "dlna-1".into(),
            name: "AVR".into(),
            protocol: "dlna".into(),
            manufacturer: "Denon".into(),
            model_name: "X3800H".into(),
            active: false,
        };
        assert_eq!(dlna_mfg.meta_label(), "Denon");

        let dlna_fallback = super::CastDeckDevice {
            usn: "dlna-2".into(),
            name: "Speaker".into(),
            protocol: "dlna".into(),
            manufacturer: String::new(),
            model_name: String::new(),
            active: false,
        };
        assert_eq!(dlna_fallback.meta_label(), "DLNA");
    }

    #[test]
    fn cast_popover_mouse_down_out_ignores_trigger_bounds_and_dismisses_outside() {
        let trigger_bounds = gpui::Bounds::new(
            gpui::point(gpui::px(900.0), gpui::px(740.0)),
            gpui::size(gpui::px(30.0), gpui::px(30.0)),
        );
        // Clicking inside #pb-cast-trigger must NOT dismiss in Capture phase so Bubble toggle closes cleanly.
        assert!(!super::should_dismiss_cast_popover_on_mouse_down_out(
            Some(trigger_bounds),
            gpui::point(gpui::px(915.0), gpui::px(755.0)),
        ));
        // Clicking outside #pb-cast-trigger dismisses the popover.
        assert!(super::should_dismiss_cast_popover_on_mouse_down_out(
            Some(trigger_bounds),
            gpui::point(gpui::px(500.0), gpui::px(400.0)),
        ));
        // Unmeasured trigger bounds safely fall back to dismissing.
        assert!(super::should_dismiss_cast_popover_on_mouse_down_out(
            None,
            gpui::point(gpui::px(915.0), gpui::px(755.0)),
        ));
    }

    #[test]
    fn auto_hide_controller_respects_cast_popover_keep_open() {
        let mut ctrl = super::AutoHideController::new(true, 120.0, 900);
        ctrl.on_pointer_move(100.0, 800.0);
        ctrl.advance_time_ms(950);
        assert!(!ctrl.revealed);

        // Opening the Cast popover sets keep_open=true, revealing and holding the bar open.
        ctrl.set_keep_open(true);
        assert!(ctrl.revealed);
        assert!(ctrl.holds_open());
        ctrl.advance_time_ms(2000);
        assert!(ctrl.revealed);

        // Closing the Cast popover releases keep_open and allows auto-hide after delay.
        ctrl.set_keep_open(false);
        ctrl.advance_time_ms(950);
        assert!(!ctrl.revealed);
    }

    #[test]
    fn disabled_seek_rail_clears_progress_dragging_and_ignores_modified_keystrokes() {
        let mut playback = crate::view_model::ShellPlaybackState::default();
        playback.is_live = true;
        playback.duration_sec = 24.0;
        let interaction = super::ShellInteractionState::default();
        *interaction.progress_dragging.lock().unwrap() = true;
        let _rail = super::render_interactive_seek_rail(
            twilight_core::AppLocale::ZhCn,
            &playback,
            "pb-standard-seek",
            false,
            3.5,
            16.0,
            true,
            1.0,
            gpui::rgba(0xffffff26).into(),
            gpui::rgb(0x60a5fa).into(),
            None,
            Some((
                gpui::rgb(0xf8fafc).opacity(0.82).into(),
                gpui::rgb(0xf8fafc).opacity(0.24).into(),
            )),
            &super::ShellActions::default(),
            &interaction,
        );
        assert!(!*interaction.progress_dragging.lock().unwrap());

        assert!(!super::should_ignore_seek_keystroke(
            &gpui::Modifiers::default()
        ));
        assert!(super::should_ignore_seek_keystroke(&gpui::Modifiers {
            alt: true,
            ..Default::default()
        }));
        assert!(super::should_ignore_seek_keystroke(&gpui::Modifiers {
            control: true,
            ..Default::default()
        }));
        assert!(super::should_ignore_seek_keystroke(&gpui::Modifiers {
            platform: true,
            ..Default::default()
        }));

        // Non-finite duration_sec (Infinity / NaN) must also disable the seek rail and clear dragging.
        for bad_dur in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let mut pb = crate::view_model::ShellPlaybackState::default();
            pb.is_live = false;
            pb.duration_sec = bad_dur;
            *interaction.progress_dragging.lock().unwrap() = true;
            let _rail = super::render_interactive_seek_rail(
                twilight_core::AppLocale::ZhCn,
                &pb,
                "pb-standard-seek",
                false,
                3.5,
                16.0,
                true,
                0.0,
                gpui::rgba(0xffffff26).into(),
                gpui::rgb(0x60a5fa).into(),
                None,
                Some((
                    gpui::rgb(0xf8fafc).opacity(0.82).into(),
                    gpui::rgb(0xf8fafc).opacity(0.24).into(),
                )),
                &super::ShellActions::default(),
                &interaction,
            );
            assert!(
                !*interaction.progress_dragging.lock().unwrap(),
                "expected progress_dragging cleared for non-finite duration {bad_dur}"
            );
        }
    }

    #[test]
    fn standard_scrub_previews_until_release_and_cancels_without_a_seek() {
        let interaction = super::ShellInteractionState::default();
        let values = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let received = values.clone();
        let actions = super::ShellActions::with_handler(move |action| {
            if let super::ShellAction::SeekRatio(value) = action {
                received.lock().unwrap().push(*value);
            }
        });
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(100.), gpui::px(0.)),
            gpui::size(gpui::px(200.), gpui::px(16.)),
        );
        let begin = || {
            *interaction.progress_dragging.lock().unwrap() = true;
            *interaction.progress_preview.lock().unwrap() =
                Some(crate::view_model::ProgressPreview { ratio: 0.1, bounds });
        };
        begin();
        super::move_seek_drag(&interaction, true, 220., &actions);
        assert!(values.lock().unwrap().is_empty());
        assert!((interaction.progress_preview.lock().unwrap().unwrap().ratio - 0.6).abs() < 0.001);
        super::finish_seek_drag(&interaction, true, 250., &actions);
        super::finish_seek_drag(&interaction, true, 280., &actions);
        assert_eq!(*values.lock().unwrap(), [0.75]);
        begin();
        super::move_seek_drag(&interaction, false, 280., &actions);
        super::finish_seek_drag(&interaction, true, 280., &actions);
        assert_eq!(*values.lock().unwrap(), [0.75]);
        assert!(interaction.progress_preview.lock().unwrap().is_none());
    }

    #[test]
    fn waveform_rail_and_stream_subtitle_and_radio_badge_follow_contracts() {
        let mut pb = crate::view_model::ShellPlaybackState::default();
        pb.track_id = Some("local:1".into());
        pb.duration_sec = 26.0;
        pb.waveform_peaks = vec![0.2, 0.9, 0.4];

        // Only the standard progress component has a waveform; the two flat modes retain time rails.
        assert!(super::player_bar_uses_waveform_rail(
            &pb,
            "pb-standard-seek"
        ));
        assert!(!super::player_bar_uses_waveform_rail(&pb, "pb-mini-seek"));
        assert!(!super::player_bar_uses_waveform_rail(
            &pb,
            "pb-compact-seek"
        ));

        // Empty peaks or live stream disable waveform rail.
        let mut empty_pb = pb.clone();
        empty_pb.waveform_peaks.clear();
        assert!(!super::player_bar_uses_waveform_rail(
            &empty_pb,
            "pb-standard-seek"
        ));

        pb.is_live = true;
        pb.is_radio = true;
        pb.track_id = Some("custom:station".into());
        pb.stream_title = Some("  Night Radio — Track B  ".into());
        assert!(!super::player_bar_uses_waveform_rail(
            &pb,
            "pb-standard-seek"
        ));
        assert!(!super::player_bar_uses_waveform_rail(&pb, "pb-mini-seek"));
        assert_eq!(super::player_bar_live_badge_label(&pb), "电台 LIVE");
        assert_eq!(
            super::player_bar_live_badge_label_for(twilight_core::AppLocale::EnUs, &pb),
            "Radio LIVE"
        );

        // Subtitle visible in Standard and Compact when live & non-empty; hidden in Mini, empty, or non-live.
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Standard, false)
                .as_deref(),
            Some("Night Radio — Track B")
        );
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Compact, false).as_deref(),
            Some("Night Radio — Track B")
        );
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Mini, false),
            None
        );
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Standard, true),
            None
        );

        pb.stream_title = Some("   ".into());
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Standard, false),
            None
        );

        pb.stream_title = Some("Night Radio — Track B".into());
        pb.is_live = false;
        assert_eq!(
            super::player_bar_stream_subtitle(&pb, super::PlayerBarMode::Standard, false),
            None
        );

        // Non-radio live stream falls back to "LIVE".
        pb.is_live = true;
        pb.is_radio = false;
        pb.track_id = Some("http:stream".into());
        assert_eq!(super::player_bar_live_badge_label(&pb), "LIVE");

        // The standard interactive rail accepts decoded waveform peaks.
        let mut wf_pb = crate::view_model::ShellPlaybackState::default();
        wf_pb.track_id = Some("local:wf".into());
        wf_pb.duration_sec = 26.0;
        wf_pb.position_sec = 13.0;
        wf_pb.waveform_peaks = (0..120)
            .map(|i| if (i / 20) % 2 == 0 { 1.0 } else { 0.06 })
            .collect();
        let interaction = super::ShellInteractionState::default();
        let _std = super::render_interactive_seek_rail(
            twilight_core::AppLocale::ZhCn,
            &wf_pb,
            "pb-standard-seek",
            false,
            3.5,
            20.0,
            true,
            0.5,
            gpui::rgba(0xffffff26).into(),
            gpui::rgb(0x60a5fa).into(),
            None,
            Some((
                gpui::rgb(0xf8fafc).opacity(0.82).into(),
                gpui::rgb(0xf8fafc).opacity(0.24).into(),
            )),
            &super::ShellActions::default(),
            &interaction,
        );
    }
}
