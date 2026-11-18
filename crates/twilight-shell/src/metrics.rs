//! Exact pixel-accurate shell metrics, window bounds, breakpoints, and frame rects.

use serde::{Deserialize, Serialize};
use twilight_ui::ShellMetrics;

/// Default desktop window width from Electron `windowState`.
pub const DEFAULT_WINDOW_WIDTH_PX: f32 = 1495.0;
/// Default desktop window height from Electron `windowState`.
pub const DEFAULT_WINDOW_HEIGHT_PX: f32 = 883.0;
/// Minimum supported desktop window width (`minWidth`).
pub const MIN_WINDOW_WIDTH_PX: f32 = 760.0;
/// Minimum supported desktop window height (`minHeight`).
pub const MIN_WINDOW_HEIGHT_PX: f32 = 692.0;

/// Fixed custom caption height (`--te-titlebar-height`).
pub const TITLEBAR_HEIGHT_PX: f32 = 40.0;
/// Minimum titlebar height allowed in custom grid templates (`min-height: 32px`).
pub const TITLEBAR_MIN_CUSTOM_HEIGHT_PX: f32 = 32.0;
/// Outer inset around non-immersive content (`--te-window-surface-inset: 4px`).
pub const WINDOW_SURFACE_INSET_PX: f32 = 4.0;
/// Inner content surface corner radius (`--te-window-surface-radius: 8px`).
pub const WINDOW_SURFACE_RADIUS_PX: f32 = 8.0;
/// Content top inset (`--te-titlebar-inset + 4px = 44px`).
pub const WINDOW_CONTENT_TOP_PX: f32 = TITLEBAR_HEIGHT_PX + WINDOW_SURFACE_INSET_PX;
/// Top padding reserved by scrolling pages (`--te-scroll-caption-clearance + 24px = 68px`).
pub const SCROLL_BEHIND_CAPTION_TOP_PADDING_PX: f32 = WINDOW_CONTENT_TOP_PX + 24.0;
/// Top padding for headerless streaming views (`44 + 40 + 20 = 104px`).
pub const STREAMING_WITHOUT_HEADER_TOP_PADDING_PX: f32 =
    WINDOW_CONTENT_TOP_PX + TITLEBAR_HEIGHT_PX + 20.0;

/// Stage expansion threshold (`@media (max-width: 1120px)` in `PlayingMusic.vue` / `StudioSplit`).
pub const BREAKPOINT_STAGE_COMPACT_PX: f32 = 1120.0;
/// Compact desktop workarea threshold (`1024px`).
pub const BREAKPOINT_DESKTOP_COMPACT_PX: f32 = 1024.0;
/// Navigation drawer overlay threshold (`@media (max-width: 900px)` in `App.vue` / `PlayerBar.css`).
pub const BREAKPOINT_NAVIGATION_DRAWER_PX: f32 = 900.0;
/// Shell compact layout & visualizer height threshold (`@media (max-width: 760px)`).
pub const BREAKPOINT_SHELL_COMPACT_PX: f32 = 760.0;
/// Narrow player bar three-column compression threshold (`@media (max-width: 680px)`).
pub const BREAKPOINT_NARROW_PLAYER_PX: f32 = 680.0;
/// Tight control / dialog compaction threshold (`@media (max-width: 620px)`).
pub const BREAKPOINT_MICRO_LAYOUT_PX: f32 = 620.0;

/// Pixel rectangle in logical shell coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct ShellRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ShellRect {
    /// Constructs a new `ShellRect`, clamping negative dimensions to zero.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        }
    }

    /// Right edge (`x + width`).
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge (`y + height`).
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// True if both dimensions are strictly positive.
    pub fn is_non_empty(self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// Checks whether a point falls inside `[x, right) x [y, bottom)`.
    pub fn contains_point(self, px: f32, py: f32) -> bool {
        self.is_non_empty()
            && px >= self.x
            && px < self.right()
            && py >= self.y
            && py < self.bottom()
    }

    /// Checks rectangular intersection against another `ShellRect`.
    pub fn intersects(self, other: Self) -> bool {
        self.is_non_empty()
            && other.is_non_empty()
            && self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

/// Logical 2D pixel dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShellSize {
    pub width: f32,
    pub height: f32,
}

impl Default for ShellSize {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH_PX,
            height: DEFAULT_WINDOW_HEIGHT_PX,
        }
    }
}

/// Per-corner pixel radii `(top_left, top_right, bottom_right, bottom_left)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct ShellCornerRadii {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl ShellCornerRadii {
    /// Uniform corner radius across all four corners.
    pub const fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// Zero radius on every corner.
    pub const fn zero() -> Self {
        Self::all(0.0)
    }

    /// Converts into GPUI `Corners<gpui::Pixels>`.
    pub fn to_gpui(self) -> gpui::Corners<gpui::Pixels> {
        gpui::Corners {
            top_left: gpui::px(self.top_left),
            top_right: gpui::px(self.top_right),
            bottom_right: gpui::px(self.bottom_right),
            bottom_left: gpui::px(self.bottom_left),
        }
    }

    /// Converts into GPUI `CornersRefinement<gpui::AbsoluteLength>` for style assignment.
    pub fn to_gpui_refinement(self) -> gpui::CornersRefinement<gpui::AbsoluteLength> {
        gpui::CornersRefinement {
            top_left: Some(gpui::px(self.top_left).into()),
            top_right: Some(gpui::px(self.top_right).into()),
            bottom_right: Some(gpui::px(self.bottom_right).into()),
            bottom_left: Some(gpui::px(self.bottom_left).into()),
        }
    }
}

/// Clamps proposed persisted window dimensions against minimum shell bounds and primary work area.
pub fn clamp_window_size(
    proposed_width: Option<f32>,
    proposed_height: Option<f32>,
    work_area_width: f32,
    work_area_height: f32,
) -> ShellSize {
    let min_w = MIN_WINDOW_WIDTH_PX.min(work_area_width.max(1.0));
    let min_h = MIN_WINDOW_HEIGHT_PX.min(work_area_height.max(1.0));
    let raw_w = proposed_width
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_WINDOW_WIDTH_PX)
        .round();
    let raw_h = proposed_height
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_WINDOW_HEIGHT_PX)
        .round();
    ShellSize {
        width: work_area_width.max(min_w).min(raw_w.max(min_w)),
        height: work_area_height.max(min_h).min(raw_h.max(min_h)),
    }
}

/// Active responsive breakpoint flags evaluated for a viewport width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellBreakpoints {
    pub below_1120_stage_compact: bool,
    pub below_1024_desktop_compact: bool,
    pub below_900_navigation_drawer: bool,
    pub below_760_shell_compact: bool,
    pub below_680_narrow_player: bool,
    pub below_620_micro_layout: bool,
}

impl ShellBreakpoints {
    /// Evaluates all responsive shell thresholds from viewport width (`<= breakpoint`).
    pub fn from_width(viewport_width: f32) -> Self {
        let w = if viewport_width.is_finite() {
            viewport_width.max(0.0)
        } else {
            DEFAULT_WINDOW_WIDTH_PX
        };
        Self {
            below_1120_stage_compact: w <= BREAKPOINT_STAGE_COMPACT_PX,
            below_1024_desktop_compact: w <= BREAKPOINT_DESKTOP_COMPACT_PX,
            below_900_navigation_drawer: w <= BREAKPOINT_NAVIGATION_DRAWER_PX,
            below_760_shell_compact: w <= BREAKPOINT_SHELL_COMPACT_PX,
            below_680_narrow_player: w <= BREAKPOINT_NARROW_PLAYER_PX,
            below_620_micro_layout: w <= BREAKPOINT_MICRO_LAYOUT_PX,
        }
    }
}

/// Resolved window-chrome frame geometry in non-custom shell layout mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShellFrameMetrics {
    pub viewport: ShellSize,
    pub breakpoints: ShellBreakpoints,
    pub titlebar_height: f32,
    pub surface_inset: f32,
    pub content_top: f32,
    pub scroll_caption_top_padding: f32,
    pub content_rect: ShellRect,
    pub content_radii: ShellCornerRadii,
    pub immersive: bool,
    pub sidebar_pushes_content: bool,
    pub content_left_padding: f32,
    pub playerbar_height: f32,
    pub playerbar_bottom_margin: f32,
    pub sidebar_width: f32,
}

impl ShellFrameMetrics {
    /// Converts frame metrics back into M0 `twilight_ui::ShellMetrics`.
    pub fn to_ui_metrics(&self) -> ShellMetrics {
        ShellMetrics {
            titlebar_height: gpui::px(self.titlebar_height),
            playerbar_height: gpui::px(self.playerbar_height),
            playerbar_bottom_margin: gpui::px(self.playerbar_bottom_margin),
            sidebar_width: gpui::px(self.sidebar_width),
        }
    }
}

/// Computes exact `App.vue` + `main.css` frame rectangles and clearance values.
pub fn resolve_shell_frame_metrics(
    viewport_width: f32,
    viewport_height: f32,
    sidebar_open: bool,
    sidebar_width: f32,
    playerbar_height: f32,
    playerbar_bottom_margin: f32,
    immersive: bool,
    scroll_behind_caption: bool,
) -> ShellFrameMetrics {
    let viewport = ShellSize {
        width: viewport_width.max(1.0),
        height: viewport_height.max(1.0),
    };
    let breakpoints = ShellBreakpoints::from_width(viewport.width);
    let surface_inset = if immersive {
        0.0
    } else {
        WINDOW_SURFACE_INSET_PX
    };
    let content_top = if immersive || scroll_behind_caption {
        0.0
    } else {
        WINDOW_CONTENT_TOP_PX
    };
    let content_bottom = if immersive {
        0.0
    } else {
        WINDOW_SURFACE_INSET_PX
    };
    let content_rect = ShellRect::new(
        surface_inset,
        content_top,
        (viewport.width - surface_inset * 2.0).max(0.0),
        (viewport.height - content_top - content_bottom).max(0.0),
    );
    let content_radii = if immersive {
        ShellCornerRadii::zero()
    } else if scroll_behind_caption {
        ShellCornerRadii {
            top_left: 0.0,
            top_right: 0.0,
            bottom_right: WINDOW_SURFACE_RADIUS_PX,
            bottom_left: WINDOW_SURFACE_RADIUS_PX,
        }
    } else {
        ShellCornerRadii::all(WINDOW_SURFACE_RADIUS_PX)
    };
    let sidebar_pushes_content =
        !immersive && !breakpoints.below_900_navigation_drawer && sidebar_open;
    let content_left_padding = if sidebar_pushes_content {
        sidebar_width.max(0.0)
    } else {
        0.0
    };
    let scroll_caption_top_padding = if immersive {
        0.0
    } else if scroll_behind_caption {
        SCROLL_BEHIND_CAPTION_TOP_PADDING_PX
    } else {
        0.0
    };
    ShellFrameMetrics {
        viewport,
        breakpoints,
        titlebar_height: TITLEBAR_HEIGHT_PX,
        surface_inset,
        content_top,
        scroll_caption_top_padding,
        content_rect,
        content_radii,
        immersive,
        sidebar_pushes_content,
        content_left_padding,
        playerbar_height,
        playerbar_bottom_margin,
        sidebar_width,
    }
}
