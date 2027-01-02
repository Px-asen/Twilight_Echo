//! SideMenu geometry, cubic-bezier easing, tree stem hierarchy, and playbar overlap clearance.

use crate::hub_pages::{DeclarativeExperienceRenderer, ExperienceUiActions, ExperienceUiEvent};
use crate::metrics::{
    BREAKPOINT_NAVIGATION_DRAWER_PX, ShellCornerRadii, ShellRect, WINDOW_CONTENT_TOP_PX,
    WINDOW_SURFACE_INSET_PX, WINDOW_SURFACE_RADIUS_PX,
};
use crate::shell_grid::resolve_preset_shell_profile;
use crate::view_model::{NavigationPageEntry, ShellAction, ShellActions, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, Hsla, MouseButton, Window, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};
use std::sync::Arc;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{ThemeIconSlot, ThemeMode};
use twilight_ui::{ActiveThemeState, ui_svg_icon};
use twilight_ui::presence_motion::{disclosure_chevron, inline_disclosure};
use crate::shell_css::{self, NAV};
use twilight_ui::native_style_scope::NativeStyleElement as _;

/// Gap maintained above an overlapping painted `PlayerBar` (`SIDE_MENU_OVERLAP_GAP = 10`).
pub const SIDE_MENU_OVERLAP_GAP_PX: f32 = 10.0;
/// Minimum width of `expanded` sidebar at default 14px body scale.
pub const SIDE_MENU_EXPANDED_MIN_PX: f32 = 208.0;
/// Maximum width of `expanded` sidebar at default 14px body scale.
pub const SIDE_MENU_EXPANDED_MAX_PX: f32 = 236.0;
/// Viewport fraction (`16vw`) used by `clamp(208px, 16vw, 236px)`.
pub const SIDE_MENU_EXPANDED_VIEWPORT_RATIO: f32 = 0.16;
/// Fixed width of `compact` sidebar at default 14px body scale (`192px`).
pub const SIDE_MENU_COMPACT_WIDTH_PX: f32 = 192.0;
/// Fixed width of `rail` icon-only sidebar (`72px`).
pub const SIDE_MENU_RAIL_WIDTH_PX: f32 = 72.0;

/// Panel slide duration (`--te-motion-panel: 280ms`).
pub const SIDE_MENU_SLIDE_DURATION_MS: f32 = 280.0;
/// Soft out-quint Bezier control points (`cubic-bezier(0.22, 1, 0.36, 1)`).
pub const SIDE_MENU_EASE_SOFT_POINTS: (f32, f32, f32, f32) = (0.22, 1.0, 0.36, 1.0);

/// Primary navigation item height (`40px`).
pub const SIDE_MENU_ROW_HEIGHT_PX: f32 = 40.0;
/// Child navigation item height inside expanded groups (`36px`).
pub const SIDE_MENU_CHILD_ROW_HEIGHT_PX: f32 = 36.0;
/// Item gap inside `.menu-nav` (`6px`).
pub const SIDE_MENU_NAV_GAP_PX: f32 = 6.0;
/// Tree stem line left offset in expanded mode (`23px`).
pub const SIDE_MENU_TREE_STEM_LEFT_EXPANDED_PX: f32 = 23.0;
/// Tree stem line left offset in compact mode (`28px`).
pub const SIDE_MENU_TREE_STEM_LEFT_COMPACT_PX: f32 = 28.0;
/// Tree stem line left offset in rail mode (`5px`).
pub const SIDE_MENU_TREE_STEM_LEFT_RAIL_PX: f32 = 5.0;
/// Tree stem line thickness (`1px`).
pub const SIDE_MENU_TREE_STEM_WIDTH_PX: f32 = 1.0;

/// Sidebar density/display mode (`html[data-te-navigation-style]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SideMenuStyle {
    #[default]
    Expanded,
    Compact,
    Rail,
}

impl SideMenuStyle {
    /// Computes exact sidebar pixel width for `viewport_width` and body font size (`14px` default).
    pub fn width_px(self, viewport_width: f32, body_font_px: f32) -> f32 {
        let scale = if body_font_px.is_finite() && body_font_px > 0.0 {
            body_font_px / 14.0
        } else {
            1.0
        };
        match self {
            Self::Expanded => {
                let min_w = SIDE_MENU_EXPANDED_MIN_PX * scale;
                let max_w = SIDE_MENU_EXPANDED_MAX_PX * scale;
                let vw_w = viewport_width.max(0.0) * SIDE_MENU_EXPANDED_VIEWPORT_RATIO;
                vw_w.clamp(min_w, max_w)
            }
            Self::Compact => SIDE_MENU_COMPACT_WIDTH_PX * scale,
            Self::Rail => SIDE_MENU_RAIL_WIDTH_PX,
        }
    }

    /// Returns exact tree stem `left` offset inside `.menu-children::before`.
    pub const fn tree_stem_left_px(self) -> f32 {
        match self {
            Self::Expanded => SIDE_MENU_TREE_STEM_LEFT_EXPANDED_PX,
            Self::Compact => SIDE_MENU_TREE_STEM_LEFT_COMPACT_PX,
            Self::Rail => SIDE_MENU_TREE_STEM_LEFT_RAIL_PX,
        }
    }

    /// Returns child item left margin inside `.menu-children`.
    pub const fn child_left_indent_px(self) -> f32 {
        match self {
            Self::Expanded => 32.0,
            Self::Compact => 36.0,
            Self::Rail => 10.0,
        }
    }
}

/// Evaluates a CSS `cubic-bezier(x1, y1, x2, y2)` easing curve at normalized time `progress in [0, 1]`.
pub fn evaluate_cubic_bezier(progress: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let t_target = progress.clamp(0.0, 1.0);
    if t_target <= 0.0 {
        return 0.0;
    }
    if t_target >= 1.0 {
        return 1.0;
    }
    let sample_x = |s: f32| -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * s * x1 + 3.0 * inv * s * s * x2 + s * s * s
    };
    let sample_dx = |s: f32| -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * x1 + 6.0 * inv * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2)
    };
    let sample_y = |s: f32| -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * s * y1 + 3.0 * inv * s * s * y2 + s * s * s
    };

    let mut s = t_target;
    for _ in 0..8 {
        let err = sample_x(s) - t_target;
        if err.abs() < 1e-5 {
            break;
        }
        let d = sample_dx(s);
        if d.abs() < 1e-6 {
            break;
        }
        s = (s - err / d).clamp(0.0, 1.0);
    }

    // Refine with bisection if Newton stalled near an inflection point.
    if (sample_x(s) - t_target).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            if sample_x(mid) < t_target {
                lo = mid;
            } else {
                hi = mid;
            }
            s = mid;
        }
    }
    sample_y(s).clamp(0.0, 1.0)
}

/// Evaluates `SideMenu` `translateX` pixel offset during its `280ms cubic-bezier(0.22, 1, 0.36, 1)` slide.
pub fn interpolate_side_menu_translate_x(
    elapsed_ms: f32,
    opening: bool,
    menu_width_px: f32,
    surface_inset_px: f32,
) -> f32 {
    let raw_t = (elapsed_ms / SIDE_MENU_SLIDE_DURATION_MS).clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = SIDE_MENU_EASE_SOFT_POINTS;
    let eased = evaluate_cubic_bezier(raw_t, x1, y1, x2, y2);
    let hidden_x = -(menu_width_px.max(0.0) + surface_inset_px.max(0.0));
    if opening {
        hidden_x * (1.0 - eased)
    } else {
        hidden_x * eased
    }
}

/// Playbar overlap metrics computed cleanly for `SideMenu` footer avoidance (`useSideMenuClearance.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct SideMenuClearance {
    pub player_bottom_clearance: f32,
    pub side_menu_bottom_offset: f32,
    pub side_menu_tools_clearance: f32,
}

/// Pure geometric port of `useSideMenuClearance.ts` with `SIDE_MENU_OVERLAP_GAP = 10px`.
pub fn compute_side_menu_clearance(
    viewport_height: f32,
    show_local_sidebar: bool,
    has_player_bar: bool,
    player_bar_hidden: bool,
    is_custom_shell_layout: bool,
    side_menu_natural_rect: ShellRect,
    player_bar_surface_rect: Option<ShellRect>,
    tool_content_rects: &[ShellRect],
) -> SideMenuClearance {
    let player_bottom_clearance = if has_player_bar && !player_bar_hidden {
        if let Some(p_rect) = player_bar_surface_rect {
            if p_rect.height > 0.0 && p_rect.bottom() > 0.0 && p_rect.y < viewport_height {
                (viewport_height - p_rect.y).ceil().max(0.0)
            } else {
                0.0
            }
        } else {
            0.0
        }
    } else {
        0.0
    };

    if !show_local_sidebar || !has_player_bar || player_bar_hidden {
        return SideMenuClearance {
            player_bottom_clearance,
            side_menu_bottom_offset: 0.0,
            side_menu_tools_clearance: 0.0,
        };
    }

    let Some(player_rect) = player_bar_surface_rect else {
        return SideMenuClearance {
            player_bottom_clearance,
            side_menu_bottom_offset: 0.0,
            side_menu_tools_clearance: 0.0,
        };
    };

    let overlaps_horizontally = player_rect.x < side_menu_natural_rect.right()
        && player_rect.right() > side_menu_natural_rect.x;
    let overlaps_vertically = player_rect.y < side_menu_natural_rect.bottom()
        && player_rect.bottom() > side_menu_natural_rect.y;

    let overlaps_tool_content = if !is_custom_shell_layout {
        covers_tools(player_rect, tool_content_rects)
    } else {
        overlaps_horizontally
    };

    let side_menu_tools_clearance = if overlaps_tool_content && overlaps_vertically
        && player_rect.height > 0.0
        && player_rect.y < viewport_height
        && player_rect.bottom() > side_menu_natural_rect.y
    {
        (side_menu_natural_rect.bottom() - player_rect.y + SIDE_MENU_OVERLAP_GAP_PX)
            .round()
            .max(0.0)
    } else {
        0.0
    };

    let side_menu_bottom_offset =
        if is_custom_shell_layout && overlaps_horizontally && overlaps_vertically {
            (viewport_height - player_rect.y + SIDE_MENU_OVERLAP_GAP_PX)
                .round()
                .max(0.0)
        } else {
            0.0
        };

    SideMenuClearance {
        player_bottom_clearance,
        side_menu_bottom_offset,
        side_menu_tools_clearance,
    }
}

// Compare horizontal ink only. Using the already shifted Y coordinates here would
// alternate between clearing the bar and falling back underneath it every frame.
pub(crate) fn covers_tools(bar: ShellRect, tools: &[ShellRect]) -> bool {
    bar.is_non_empty() && tools.iter().any(|r| r.is_non_empty() && bar.x < r.right() && bar.right() > r.x)
}

#[derive(Clone, Default)]
pub(crate) struct ToolInk(pub(crate) Rc<RefCell<Vec<ShellRect>>>);

impl ToolInk {
    pub(crate) fn record(&self, b: gpui::Bounds<gpui::Pixels>) {
        self.0.borrow_mut().push(ShellRect::new(
            b.left().as_f32(), b.top().as_f32(), b.size.width.as_f32(), b.size.height.as_f32(),
        ));
    }

    fn label(&self, element: gpui::Div, title: &str) -> gpui::Div {
        let ink = self.clone();
        let title = gpui::SharedString::from(title.to_owned());
        element.on_children_prepainted(move |bounds, w, _| {
            let Some(mut b) = bounds.first().copied() else { return };
            let style = w.text_style();
            let size = style.font_size.to_pixels(w.rem_size());
            let line = w.text_system().shape_line(title.clone(), size, &[style.to_run(title.len())], None);
            b.size.width = b.size.width.min(line.width);
            ink.record(b);
        })
    }
}

/// Complete resolved pixel geometry of `SideMenu`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SideMenuGeometry {
    pub bounds: ShellRect,
    pub outer_radii: ShellCornerRadii,
    pub style: SideMenuStyle,
    pub row_height_px: f32,
    pub child_row_height_px: f32,
    pub tree_stem_left_px: f32,
    pub child_indent_px: f32,
    pub is_overlay_drawer: bool,
    pub clearance: SideMenuClearance,
}

/// Maps `twilight-theme` Studio `ThemeNavigationStyle` onto shell [`SideMenuStyle`].
pub const fn side_menu_style_from_theme(
    style: twilight_theme::ThemeNavigationStyle,
) -> SideMenuStyle {
    match style {
        twilight_theme::ThemeNavigationStyle::Expanded => SideMenuStyle::Expanded,
        twilight_theme::ThemeNavigationStyle::Compact => SideMenuStyle::Compact,
        twilight_theme::ThemeNavigationStyle::Rail => SideMenuStyle::Rail,
    }
}

/// Computes `SideMenu` bounds taking preset overrides, drawer breakpoint (`900px`), and clearance into account.
pub fn resolve_side_menu_geometry(
    model: &ShellViewModel,
    player_bar_surface_rect: Option<ShellRect>,
) -> SideMenuGeometry {
    resolve_side_menu_geometry_with_override(model, player_bar_surface_rect, None)
}

/// Computes `SideMenu` bounds honoring an optional explicit [`SideMenuStyle`] override from `ThemeModes`.
pub fn resolve_side_menu_geometry_with_override(
    model: &ShellViewModel,
    player_bar_surface_rect: Option<ShellRect>,
    style_override: Option<SideMenuStyle>,
) -> SideMenuGeometry {
    let native_body=if model.preset_id==BuiltInThemePresetId::StudioSplit {13.}else{14.};
    resolve_side_menu_geometry_at_font(model,player_bar_surface_rect,style_override,native_body)
}

pub(crate) fn resolve_side_menu_geometry_at_font(model:&ShellViewModel, player_bar_surface_rect:Option<ShellRect>, style_override:Option<SideMenuStyle>, body:f32)->SideMenuGeometry {

    let vw = model.window.width.max(1.0);
    let vh = model.window.height.max(1.0);
    let profile = resolve_preset_shell_profile(model.preset_id);
    let style = if let Some(explicit) = style_override {
        explicit
    } else if profile.default_rail_navigation && model.side_menu_style == SideMenuStyle::Expanded
    {
        SideMenuStyle::Rail
    } else {
        model.side_menu_style
    };
    let width = if model.appearance_reference_preview && style == SideMenuStyle::Expanded {
        224.
    } else {
        style.width_px(vw, body)
    };
    let is_custom = model.custom_layout.is_some();

    let top = if !is_custom {
        profile
            .navigation
            .top_inset_px
            .unwrap_or(WINDOW_CONTENT_TOP_PX)
    } else {
        WINDOW_CONTENT_TOP_PX
    };
    let natural_bottom_inset = if !is_custom {
        profile
            .navigation
            .bottom_inset_px
            .unwrap_or(WINDOW_SURFACE_INSET_PX)
    } else {
        WINDOW_SURFACE_INSET_PX
    };
    let left = if !is_custom && model.preset_id!=BuiltInThemePresetId::AuroraReference {
        WINDOW_SURFACE_INSET_PX
    } else {
        0.0
    };
    let natural_rect = ShellRect::new(left, top, width, (vh - top - natural_bottom_inset).max(0.0));

    // First layout without a text system. The live menu refines this estimate with
    // the shaped labels and themed icon positions before the frame is painted.
    let tool = if style == SideMenuStyle::Rail {
        ShellRect::new(left + (width - 22.) / 2., vh - 80., 22., 40.)
    } else {
        let label_em = if model.locale == twilight_core::AppLocale::EnUs { 6.5 } else { 4. };
        let size = body * if style == SideMenuStyle::Compact { 12. / 14. } else { 13. / 14. };
        ShellRect::new(left + 24., vh - 80., (32. + label_em * size).min(width - 48.), 40.)
    };
    let clearance = compute_side_menu_clearance(
        vh,
        model.menu_open && !model.window.immersive,
        model.window.has_player_bar,
        model.window.player_bar_hidden_flag,
        is_custom,
        natural_rect,
        player_bar_surface_rect,
        &[tool],
    );

    let final_bottom = natural_bottom_inset.max(clearance.side_menu_bottom_offset);
    let bounds = ShellRect::new(left, top, width, (vh - top - final_bottom).max(0.0));

    let outer_radii = if !is_custom
        && matches!(
            model.preset_id,
            BuiltInThemePresetId::AuroraReference | BuiltInThemePresetId::ObsidianGlass | BuiltInThemePresetId::PaperLight
        ) {
        profile.navigation.outer_radii
    } else if !is_custom {
        ShellCornerRadii {
            top_left: WINDOW_SURFACE_RADIUS_PX,
            top_right: profile.navigation.outer_radii.top_right,
            bottom_right: profile.navigation.outer_radii.bottom_right,
            bottom_left: WINDOW_SURFACE_RADIUS_PX,
        }
    } else {
        ShellCornerRadii::zero()
    };

    SideMenuGeometry {
        bounds,
        outer_radii,
        style,
        row_height_px: profile.navigation.item_height_px,
        child_row_height_px: SIDE_MENU_CHILD_ROW_HEIGHT_PX,
        tree_stem_left_px: style.tree_stem_left_px(),
        child_indent_px: style.child_left_indent_px(),
        is_overlay_drawer: vw <= BREAKPOINT_NAVIGATION_DRAWER_PX,
        clearance,
    }
}

fn nav_palette(model: &ShellViewModel) -> (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = model.theme_mode == ThemeMode::Dark;
    let bg = if matches!(
        model.preset_id,
        BuiltInThemePresetId::ZenMinimal | BuiltInThemePresetId::TwilightEchoDefault
    ) {
        rgba(0x00000000).into()
    } else if dark {
        rgb(0x13151a).into()
    } else {
        rgb(0xf8f9fc).into()
    };
    let text: Hsla = if dark {
        rgba(0xe2e8f0e6).into()
    } else {
        rgb(0x334155).into()
    };
    let active_bg: Hsla = if model.preset_id == BuiltInThemePresetId::ZenMinimal {
        rgba(0x00000000).into()
    } else if dark {
        rgba(0x3b82f624).into()
    } else {
        rgba(0x2563eb18).into()
    };
    let hover_bg: Hsla = if dark {
        rgba(0xffffff0e).into()
    } else {
        rgba(0x0f172a0b).into()
    };
    let accent: Hsla = if dark {
        rgb(0x60a5fa).into()
    } else {
        rgb(0x2563eb).into()
    };
    let hairline: Hsla = if dark {
        rgba(0x94a3b829).into()
    } else {
        rgba(0x0f172a14).into()
    };
    (bg, text, active_bg, hover_bg, accent, hairline)
}

pub(crate) fn slot_for_nav_entry(icon: &str, id: &str) -> ThemeIconSlot {
    let icon_lower = icon.trim().to_ascii_lowercase();
    match icon_lower.as_str() {
        "navigation.home" => return ThemeIconSlot::NavigationHome,
        "navigation.songs" => return ThemeIconSlot::NavigationSongs,
        "navigation.artists" => return ThemeIconSlot::NavigationArtists,
        "navigation.albums" => return ThemeIconSlot::NavigationAlbums,
        "navigation.genres" => return ThemeIconSlot::NavigationGenres,
        "navigation.playlists" => return ThemeIconSlot::NavigationPlaylists,
        "navigation.folders" => return ThemeIconSlot::NavigationFolders,
        "navigation.recent" => return ThemeIconSlot::NavigationRecent,
        "navigation.analytics" => return ThemeIconSlot::NavigationAnalytics,
        "navigation.streaming" => return ThemeIconSlot::NavigationStreaming,
        "navigation.radio" => return ThemeIconSlot::NavigationRadio,
        "navigation.network" => return ThemeIconSlot::NavigationNetwork,
        "navigation.zones" => return ThemeIconSlot::NavigationZones,
        "navigation.plugin" => return ThemeIconSlot::NavigationPlugin,
        "navigation.cloud" => return ThemeIconSlot::NavigationCloud,
        "navigation.favorite" => return ThemeIconSlot::NavigationFavorite,
        "navigation.import" => return ThemeIconSlot::NavigationImport,
        _ => {}
    }

    let id_lower = id.to_ascii_lowercase();
    if id_lower.contains("home") {
        ThemeIconSlot::NavigationHome
    } else if id_lower.contains("search") {
        ThemeIconSlot::NavigationSearch
    } else if id_lower.contains("song") || id_lower.contains("library") {
        ThemeIconSlot::NavigationSongs
    } else if id_lower.contains("artist") {
        ThemeIconSlot::NavigationArtists
    } else if id_lower.contains("album") {
        ThemeIconSlot::NavigationAlbums
    } else if id_lower.contains("genre") {
        ThemeIconSlot::NavigationGenres
    } else if id_lower.contains("playlist") {
        ThemeIconSlot::NavigationPlaylists
    } else if id_lower.contains("folder") {
        ThemeIconSlot::NavigationFolders
    } else if id_lower.contains("recent") {
        ThemeIconSlot::NavigationRecent
    } else if id_lower.contains("analytic") || id_lower.contains("stat") {
        ThemeIconSlot::NavigationAnalytics
    } else if id_lower.contains("stream") || id_lower.contains("online") {
        ThemeIconSlot::NavigationStreaming
    } else if id_lower.contains("radio") || id_lower.contains("podcast") {
        ThemeIconSlot::NavigationRadio
    } else if id_lower.contains("net") || id_lower.contains("nas") || id_lower.contains("dav") {
        ThemeIconSlot::NavigationNetwork
    } else if id_lower.contains("zone") || id_lower.contains("cast") || id_lower.contains("room") {
        ThemeIconSlot::NavigationZones
    } else if id_lower.contains("plug") {
        ThemeIconSlot::NavigationPlugin
    } else if id_lower.contains("cloud") {
        ThemeIconSlot::NavigationCloud
    } else {
        ThemeIconSlot::NavigationSongs
    }
}

/// Pixel-space equivalent of Neon’s two-cut `clip-path`; keep the control a real
/// navigation button so scrolling, hit testing and group expansion stay native.
fn neon_tile_surface(active:bool,accent:Hsla,foreground:Hsla)->impl IntoElement {
    gpui::canvas(|b,_,_|b,move |_,b,win,_|{
        let x=b.origin.x.as_f32();let y=b.origin.y.as_f32();let w=b.size.width.as_f32();let h=b.size.height.as_f32();
        let path=[(12.,0.),(w,0.),(w,h-12.),(w-12.,h),(0.,h),(0.,12.)].map(|(u,v)|gpui::point(px(x+u),px(y+v)));
        let mut fill=gpui::PathBuilder::fill();fill.add_polygon(&path,true);
        let bg=if active {accent.opacity(0.22)}else if foreground.l>0.5{gpui::rgba(0x170b2642).into()}else{gpui::rgba(0xfff8fa5a).into()};
        if let Ok(p)=fill.build(){win.paint_path(p,bg);}
        if active {let mut edge=gpui::PathBuilder::stroke(px(1.));edge.add_polygon(&path,true);if let Ok(p)=edge.build(){win.paint_path(p,accent.opacity(0.40));}}
    }).absolute().inset_0().size_full()
}
fn render_nav_row(
    marker: Option<&crate::navigation_marker::RowBounds>,
    tools: Option<&ToolInk>,
    keys:Option<&crate::sidebar_focus::Keys>,
    preset:BuiltInThemePresetId,
    id: impl Into<gpui::ElementId>,
    title: &str,
    icon_slot: ThemeIconSlot,
    custom_icon: Option<&str>,
    active: bool,
    is_child: bool,
    rail: bool,
    zen_dot: bool,
    row_height: f32,
    icon_px: f32,
    item_radius: f32,
    label_style: Option<(f32, Option<Hsla>)>,
    label_alpha: Option<f32>,
    text_color: Hsla,
    active_bg: Hsla,
    hover_bg: Hsla,
    accent: Hsla,
    on_click_action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let fg=if preset==BuiltInThemePresetId::TwilightEchoDefault&&active{accent}else{text_color};
    let id = id.into();
    let audit_id = id.to_string();let key=audit_id.clone();let key_act=on_click_action.clone();
    let mut row = div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx)
        })
        .id(id)
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(row_height))
        .flex_shrink_0()
        .w_full()
        .rounded(px(item_radius))
        .gap(px(10.0))
        .px(px(if rail {
            0.0
        } else if is_child {
            10.0
        } else {
            12.0
        }))
        .bg(if active && marker.is_none() {
            active_bg
        } else {
            rgba(0x00000000).into()
        })
        .text_color(fg)
        .cursor_pointer();

    row=crate::sidebar_focus::button(row,keys,key,title,actions,on_click_action);
    let tile=preset==BuiltInThemePresetId::NeonGradient && !rail;
    let rack=preset==BuiltInThemePresetId::StudioSplit && !rail;
    if tile {
        row=row.relative().flex_col().justify_center().gap(px(3.)).h(px(64.5)).rounded(px(0.)).bg(gpui::rgba(0)).child(neon_tile_surface(active,accent,fg));
    }else if rack{
        row=row.h(px(34.)).gap(px(8.)).border_b_1().border_color(text_color.opacity(0.15)).rounded(px(0.)).bg(if active{if marker.is_some(){gpui::transparent_black()}else{active_bg}}else if fg.l>0.5{gpui::rgba(0x0e1011df).into()}else{gpui::rgb(0xf7f8fa).into()}).font_family("Cascadia Mono");
    }
    if rail { row = row.justify_center();
    }

    if active && zen_dot {
        row = row.child(
            div()
                .absolute()
                .bottom(px(2.0))
                .left(px(rail.then_some(34.5).unwrap_or(18.0)))
                .w(px(3.0))
                .h(px(3.0))
                .rounded_full()
                .bg(accent),
        );
    }

    if !is_child || rail {
        row = row.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px((icon_px + 4.0).max(22.0)))
                .h(px((icon_px + 4.0).max(22.0)))
                .flex_shrink_0()
                .child(custom_icon.map(|class|twilight_ui::icons::contribution_icon(class,px(icon_px),fg)).unwrap_or_else(||shell_css::NavigationIcon(icon_slot,icon_px,active).into_any_element()))
                .css_scope("span", &["item-icon"]).css_attribute(NAV, "")
                .when_some(tools.cloned(), |d, ink| d.observe_bounds(move |b, _, _| ink.record(b))),
        );
    }

    if !rail {
        row = row.child(
            div()
                .when(!tile,|d|d.flex_1())
                .min_w(px(0.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(if tile{10.}else if rack{11.}else if preset==BuiltInThemePresetId::AuroraReference{12.}else{13.}))
                .line_height(px(if is_child { 21.45 } else { 23.1 }))
                .when_some(label_style, |d,(size,color)| d.text_size(px(size)).line_height(px(size*1.65)).when_some(color, |d,c|d.text_color(c)))
                .font_weight(FontWeight::MEDIUM)
                .when_some(tools, |d, ink| ink.label(d, title))
                .child(super::sidebar_motion::label(title, label_alpha)).css_scope("span", &["item-label"]).css_attribute(NAV, ""),
        );
    }

    let mut classes = vec!["menu-item"];
    if active { classes.push("active"); }
    if is_child { classes.push("menu-child"); }
    if matches!(key_act, ShellAction::OpenImportDialog | ShellAction::OpenNavigationEditor) {
        classes.push("toolbar-item");
    }
    let mut row = shell_css::button(row, &classes, NAV,
        (!active && preset != BuiltInThemePresetId::NeonGradient).then_some(hover_bg),
        keys.map(|_| (2., accent)));
    if let ShellAction::SelectPage(id) = key_act {
        row = row.css_attribute("data-page-id", &id);
        if active { row = row.css_attribute("aria-current", "page"); }
    }
    if let Some(target) = marker.filter(|_| active).cloned() {
        row = row.observe_bounds(move |b, _, _| target.set(Some(b)));
    }
    row.into_any_element()
}

fn render_group_header_row(
    marker: Option<&crate::navigation_marker::RowBounds>,
    keys:Option<&crate::sidebar_focus::Keys>,
    preset:BuiltInThemePresetId,
    id: impl Into<gpui::ElementId>,
    title: &str,
    group_id: &str,
    is_expanded: bool,
    fraction: f32,
    active: bool,
    rail: bool,
    row_height: f32,
    item_radius: f32,
    label_style: Option<(f32, Option<Hsla>)>,
    label_alpha: Option<f32>,
    text_color: Hsla,
    active_bg: Hsla,
    hover_bg: Hsla,
    accent: Hsla,
    actions: ShellActions,
) -> AnyElement {
    let lead_slot = if group_id == "streaming" {
        ThemeIconSlot::NavigationStreaming
    } else if group_id == "connect" {
        ThemeIconSlot::NavigationNetwork
    } else {
        ThemeIconSlot::NavigationSongs
    };
    let fg=if preset==BuiltInThemePresetId::TwilightEchoDefault&&active&&!is_expanded{accent}else{text_color};
    let id = id.into();
    let audit_id = id.to_string();let key=audit_id.clone();

    let mut row = div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx)
        })
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .h(px(row_height))
        .flex_shrink_0()
        .w_full()
        .rounded(px(item_radius))
        .gap(px(10.0))
        .px(px(if rail { 0.0 } else { 12.0 }))
        .bg(if active && !is_expanded && marker.is_none() {
            active_bg
        } else {
            rgba(0x00000000).into()
        })
        .text_color(fg)
        .cursor_pointer();

    row=crate::sidebar_focus::button(row,keys,key,title,actions,ShellAction::ToggleGroup(group_id.to_string()))
        .aria_expanded(is_expanded);
    let tile=preset==BuiltInThemePresetId::NeonGradient && !rail;
    let rack=preset==BuiltInThemePresetId::StudioSplit && !rail;
    if tile {
        row=row.relative().flex_col().justify_center().gap(px(3.)).h(px(64.5)).rounded(px(0.)).bg(gpui::rgba(0)).child(neon_tile_surface(active,accent,fg));
    }else if rack{
        row=row.h(px(34.)).gap(px(8.)).border_b_1().border_color(text_color.opacity(0.15)).rounded(px(0.)).bg(if active{if marker.is_some(){gpui::transparent_black()}else{active_bg}}else if fg.l>0.5{gpui::rgba(0x0e1011df).into()}else{gpui::rgb(0xf7f8fa).into()}).font_family("Cascadia Mono");
    }
    if rail { row = row.justify_center();
    }

    row = row.child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(22.0))
            .h(px(22.0))
            .flex_shrink_0()
            .child(shell_css::NavigationIcon(lead_slot, 18.0, active && !is_expanded))
            .css_scope("span", &["item-icon"]).css_attribute(NAV, ""),
    );

    if !rail {
        row = row
            .child(
                div()
                    .when(!tile,|d|d.flex_1())
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(if tile{10.}else if rack{11.}else if preset==BuiltInThemePresetId::AuroraReference{12.}else{13.}))
                    .line_height(px(if tile{13.}else{22.}))
                    .when_some(label_style, |d,(size,color)| d.text_size(px(size)).line_height(px(size*1.65)).when_some(color, |d,c|d.text_color(c)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(super::sidebar_motion::label(title, label_alpha)).css_scope("span", &["item-label"]).css_attribute(NAV, ""),
            )
            .when(!tile, |d| d.child(disclosure_chevron(fraction, px(12.), fg.opacity(0.7), true)));
    }

    let mut classes = vec!["menu-item", "menu-group-toggle"];
    if active && !is_expanded { classes.push("active"); }
    let mut row = shell_css::button(row, &classes, NAV,
        (!active && preset != BuiltInThemePresetId::NeonGradient).then_some(hover_bg),
        keys.map(|_| (2., accent)))
        .css_attribute("aria-expanded", if is_expanded {"true"} else {"false"});
    if let Some(target) = marker.filter(|_| active).cloned() {
        row = row.observe_bounds(move |b, _, _| target.set(Some(b)));
    }
    row.into_any_element()
}

/// Renders the exact `SideMenu` column with groups, tree stems, tool actions, and bottom clearance.
pub fn render_side_menu(
    model: &ShellViewModel,
    geometry: &SideMenuGeometry,
    actions: &ShellActions,
) -> AnyElement {
    render_side_menu_with_theme(model, geometry, actions, None, None)
}

/// Renders `SideMenu` honoring `ActiveThemeState` (`LiquidGlassSettings::navigation_enabled`,
/// `AppearanceLayers::Navigation`, `ThemeModes::navigation`, `icons.family`, and `ui_density`).
/// Default height for expanded sidebar widgets (`experience.sidebar?.height ?? 144`).
pub const SIDEBAR_WIDGET_DEFAULT_HEIGHT_PX: f32 = 144.0;
pub const SIDEBAR_WIDGET_MIN_HEIGHT_PX: f32 = 64.0;
pub const SIDEBAR_WIDGET_MAX_HEIGHT_PX: f32 = 480.0;

/// Content variant for a [`SidebarWidgetEntry`] (`SidebarWidgets.vue` parity).
#[derive(Debug, Clone, PartialEq)]
pub enum SidebarWidgetKind {
    SdkBattery,
    Declarative(serde_json::Value),
    Command {
        command: Option<String>,
        description: Option<String>,
    },
    HtmlPlaceholder {
        entry_path: Option<String>,
    },
}

/// Installed sidebar widget / `launch: "sidebar"` experience entry rendered in `SideMenu`.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarWidgetEntry {
    pub plugin_id: String,
    pub widget_id: String,
    pub title: String,
    pub height_px: f32,
    pub body: SidebarWidgetKind,
}

impl SidebarWidgetEntry {
    pub fn flyout_key(&self) -> String {
        format!("{}:{}", self.plugin_id, self.widget_id)
    }

    pub fn clamped_height_px(&self) -> f32 {
        let h = if self.height_px.is_finite() && self.height_px > 0.0 {
            self.height_px
        } else {
            SIDEBAR_WIDGET_DEFAULT_HEIGHT_PX
        };
        h.clamp(SIDEBAR_WIDGET_MIN_HEIGHT_PX, SIDEBAR_WIDGET_MAX_HEIGHT_PX)
    }
}

/// GPUI Global bridging plugin sidebar widgets (`ExperienceLaunch::Sidebar` + `SidebarWidget`)
/// into `SideMenu`.
#[derive(Clone, Default)]
pub struct SidebarWidgetsState {
    pub entries: Vec<SidebarWidgetEntry>,
    pub active_flyout_key: Option<String>,
    pub on_action: Option<Arc<dyn Fn(String, String, ExperienceUiEvent) + Send + Sync>>,
    pub on_command: Option<Arc<dyn Fn(String, String, String) + Send + Sync>>,
}

impl gpui::Global for SidebarWidgetsState {}

#[derive(IntoElement)]
struct SidebarWidgetsView {
    explicit_state: Option<SidebarWidgetsState>,
    tier: u32,
    rail: bool,
    text_color: Hsla,
    hover_bg: Hsla,
    accent: Hsla,
    hairline: Hsla,
    actions: ShellActions,
    nova: Option<NovaWidgetInk>,
}

/// Flat inks for plugin widgets inside the Nova sidebar: borderless rounded fields instead of
/// outlined cards.
#[derive(Clone, Copy)]
pub(crate) struct NovaWidgetInk {
    pub field: Hsla,
    pub hover: Hsla,
    pub accent: Hsla,
    pub hair: Hsla,
}

pub(crate) fn nova_widgets(
    state: Option<SidebarWidgetsState>,
    tier: u32,
    rail: bool,
    text: Hsla,
    ink: NovaWidgetInk,
    actions: ShellActions,
) -> AnyElement {
    SidebarWidgetsView {
        explicit_state: state,
        tier,
        rail,
        text_color: text,
        hover_bg: ink.hover,
        accent: ink.accent,
        hairline: ink.hair,
        actions,
        nova: Some(ink),
    }
    .into_any_element()
}

impl RenderOnce for SidebarWidgetsView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const WIDGET_GRID: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="3" y="3" width="5" height="5" rx="1"/><rect x="12" y="3" width="5" height="5" rx="1"/><rect x="3" y="12" width="5" height="5" rx="1"/><rect x="12" y="12" width="5" height="5" rx="1"/></svg>"#;
        let state = self
            .explicit_state
            .or_else(|| cx.try_global::<SidebarWidgetsState>().cloned())
            .unwrap_or_default();
        if state.entries.is_empty() {
            return div().into_any_element();
        }

        let ui_locale = twilight_ui::ActiveLocaleState::current(cx);
        let theme = ActiveThemeState::for_window(window,cx);
        let nav_color = |var: &str, token: &str, fallback: Hsla| {
            theme.and_then(|t| t.runtime.css_variables.get(var)
                .and_then(|s| twilight_ui::parse_css_color(s))
                .or_else(|| t.tokens.color_opt(token))).unwrap_or(fallback)
        };
        let border = nav_color("--te-navigation-border", "navigation.border", self.hairline);
        let hover = nav_color("--te-navigation-hover", "navigation.hover", self.hover_bg);
        let focus = nav_color("--te-navigation-indicator", "navigation.indicator", self.accent);
        let card_bg = theme
            .map(|t| t.palette.card_bg.opacity(0.48))
            .unwrap_or_else(|| rgba(0x1e20287a).into());
        let icon_color = theme
            .map(|t| t.tokens.color("navigation.icon"))
            .unwrap_or_else(|| self.text_color.opacity(0.76));
        let card_radius = theme
            .map(|t| t.palette.control_radius_lg)
            .unwrap_or_else(|| px(10.0));
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| self.text_color.opacity(0.62));
        let (border, hover, focus, card_bg, card_radius) = match self.nova {
            Some(n) => (gpui::transparent_black(), n.hover, n.accent, n.field, px(20.0)),
            None => (border, hover, focus, card_bg, card_radius),
        };

        let mut stack = div()
            .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("sidebar-widgets-installed".into(),bounds,cx))
            .id("sidebar-widgets")
            .mt_auto()
            .pt(px(12.0))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(8.0))
            .min_w(px(0.0));

        for (idx, entry) in state.entries.iter().enumerate() {
            let key = entry.flyout_key();
            let toggle_id = gpui::SharedString::from(format!("sidebar-widget-toggle-{idx}"));
            let is_flyout_active = state.active_flyout_key.as_deref() == Some(key.as_str());

            if self.rail {
                let actions = self.actions.clone();
                let flyout_key = key.clone();
                stack = stack.child(
                    div()
                        .id(gpui::SharedString::from(format!("sidebar-widget-{idx}")))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .on_children_prepainted({let id=toggle_id.to_string();move|b,_,cx|twilight_ui::audit::record(id.clone(),b,cx)})
                                .id(toggle_id).focusable().tab_stop(true)
                                .role(gpui::Role::Button)
                                .aria_label(entry.title.clone())
                                .aria_expanded(is_flyout_active)
                                .w(px(44.0))
                                .h(px(40.0))
                                .ml(px(6.0))
                                .rounded(card_radius)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .focus_visible(move |s| s.border_2().border_color(focus))
                                .on_click( move |_, _w, cx| {
                                    cx.stop_propagation();
                                    actions.dispatch(&ShellAction::TogglePluginFlyout(
                                        flyout_key.clone(),
                                    ));
                                })
                                .child(ui_svg_icon(
                                    WIDGET_GRID,
                                    px(18.0),
                                    icon_color,
                                )),
                        ),
                );
                continue;
            }

            let collapsed_state = window.use_keyed_state(
                gpui::SharedString::from(format!("sidebar-widget-collapsed-{key}")),
                cx,
                |_, _| false,
            );
            let expanded = !*collapsed_state.read(cx);
            let toggle_state = collapsed_state.clone();

            let mut header = div()
                .on_children_prepainted({let id=toggle_id.to_string();move|b,_,cx|twilight_ui::audit::record(id.clone(),b,cx)})
                .id(toggle_id).focusable().tab_stop(true)
                .role(gpui::Role::Button)
                .aria_label(entry.title.clone())
                .aria_expanded(expanded)
                .w_full()
                .min_h(px(36.0))
                .px(px(10.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .rounded(card_radius)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .focus_visible(move |s| s.border_2().border_color(focus))
                .on_click(move |_, win, cx| {
                    cx.stop_propagation();
                    toggle_state.update(cx, |c, _| *c = !*c);
                    win.refresh();
                })
                .child(ui_svg_icon(WIDGET_GRID, px(18.0), icon_color))
                .child(
                    div().flex_1().min_w(px(0.0)).truncate().text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD).child(entry.title.clone()),
                );
            let card = div()
                .id(gpui::SharedString::from(format!("sidebar-widget-{idx}")))
                .min_w(px(0.0))
                .overflow_hidden()
                .border_1()
                .border_color(border)
                .rounded(card_radius)
                .bg(card_bg)
                .text_color(self.text_color);

            let body = expanded.then(|| {
                let body_h = entry.clamped_height_px();
                let body_el: AnyElement = match &entry.body {
                    SidebarWidgetKind::Declarative(schema_json) => {
                        let plugin_id = entry.plugin_id.clone();
                        let widget_id = entry.widget_id.clone();
                        let on_action = state.on_action.clone();
                        let ui_actions = ExperienceUiActions::with_handler(move |ev| {
                            if let Some(ref cb) = on_action {
                                cb(plugin_id.clone(), widget_id.clone(), ev.clone());
                            }
                        });
                        DeclarativeExperienceRenderer::from_json(
                            entry.plugin_id.clone(),
                            schema_json,
                            ui_actions,
                        )
                        .into_any_element()
                    }
                    SidebarWidgetKind::Command {
                        command,
                        description,
                    } => {
                        let desc = description
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                twilight_ui::l(
                                    ui_locale,
                                    "扩展侧栏小组件",
                                    "Extension sidebar widget",
                                )
                                .to_string()
                            });
                        let mut box_el = div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(div().text_size(px(11.5)).text_color(muted).child(desc));
                        if let Some(cmd) = command.clone().filter(|s| !s.trim().is_empty()) {
                            let on_cmd = state.on_command.clone();
                            let pid = entry.plugin_id.clone();
                            let wid = entry.widget_id.clone();
                            let accent = self.accent;
                            let hairline = self.hairline;
                            box_el = box_el.child(
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "sidebar-widget-cmd-{idx}"
                                    )))
                                    .self_start()
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(7.0))
                                    .border_1()
                                    .border_color(hairline)
                                    .bg(accent.opacity(0.14))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.text_color)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(accent.opacity(0.24)))
                                    .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                                        cx.stop_propagation();
                                        if let Some(ref cb) = on_cmd {
                                            cb(pid.clone(), wid.clone(), cmd.clone());
                                        }
                                    })
                                    .child(twilight_ui::l(ui_locale, "运行", "Run")),
                            );
                        }
                        box_el.into_any_element()
                    }
                    SidebarWidgetKind::SdkBattery => crate::sdk_battery::Battery::inline().into_any_element(),
                    SidebarWidgetKind::HtmlPlaceholder { .. } => crate::html_experience::HtmlExperience::new(
                        entry.plugin_id.clone(),entry.widget_id.clone(),entry.title.clone(),crate::html_experience::Placement::Sidebar,
                    ).into_any_element(),
                };

                div()
                        .id(gpui::SharedString::from(format!("sidebar-widget-body-{idx}")))
                        .w_full()
                        .h(px(body_h))
                        .max_h(px(SIDEBAR_WIDGET_MAX_HEIGHT_PX))
                        .overflow_y_scroll()
                        .when(!matches!(entry.body,SidebarWidgetKind::SdkBattery|SidebarWidgetKind::HtmlPlaceholder{..}),|d|d.px(px(10.)).pb(px(10.)))
                        .child(body_el).into_any_element()
            });
            let (fraction, body) = inline_disclosure(
                &format!("sidebar-widget-{key}"), body, self.tier, 0., window, cx,
            );
            header = header.child(disclosure_chevron(fraction, px(11.), icon_color, true));
            stack = stack.child(card.child(header).children(body));
        }

        stack.into_any_element()
    }
}

/// Renders the primary `SideMenu` surface including optional theme material/skin and `SidebarWidgets`.
pub fn render_side_menu_with_theme(
    model: &ShellViewModel,
    geometry: &SideMenuGeometry,
    actions: &ShellActions,
    theme: Option<&twilight_ui::ActiveThemeState>,
    nav_glass: Option<&std::sync::Arc<twilight_gpu_fx::LiquidGlassSurface>>,
) -> AnyElement {
    render_menu_controls_with_widgets(model, geometry, actions, theme, nav_glass, None, None, None, None)
}

pub(super) const GLASS_NAV_RADIUS: f32 = 18.0;

pub(super) fn navigation_glass(
    theme: &ActiveThemeState,
    layer: &twilight_ui::ResolvedAppearanceLayer,
    surface: Option<&Arc<twilight_gpu_fx::LiquidGlassSurface>>,
) -> (Option<twilight_ui::LiquidGlassBox>, Option<twilight_ui::LiquidGlassBox>) {
    let enabled = theme.surface_material != twilight_theme::SurfaceMaterial::Transparent;
    let panel = layer.uses_liquid_glass(enabled && theme.liquid_glass.full_navigation_enabled);
    if !panel && !layer.uses_liquid_glass(enabled && theme.liquid_glass.navigation_enabled) {
        return (None, None);
    }
    let params = ActiveThemeState::chrome_glass_params(
        Some(theme), theme.material_tone(), true, Some(&layer.raw.material),
    );
    let mut lens = twilight_ui::LiquidGlassBox::floating("sidebar-lens", px(GLASS_NAV_RADIUS))
        .params(params)
        .box_shadows(Vec::new());
    if let Some(surface) = surface {
        lens = lens.surface(surface.clone());
    }
    if panel {
        (Some(lens.absolute().inset_0().size_full()), None)
    } else {
        (None, Some(lens))
    }
}

pub(crate) fn render_menu_controls_with_widgets(
    model: &ShellViewModel,
    geometry: &SideMenuGeometry,
    actions: &ShellActions,
    theme: Option<&twilight_ui::ActiveThemeState>,
    nav_glass: Option<&std::sync::Arc<twilight_gpu_fx::LiquidGlassSurface>>,
    keys: Option<&crate::sidebar_focus::Keys>,
    widgets: Option<SidebarWidgetsState>,
    label_alpha: Option<f32>,
    mut live: Option<(&mut Window, &mut App, Option<ShellRect>)>,
) -> AnyElement {
    let profile = resolve_preset_shell_profile(model.preset_id);
    let (mut bg, mut text_color, mut active_bg, hover_bg, mut accent, hairline) = nav_palette(model);
    let rail = geometry.style == SideMenuStyle::Rail;
    let zen_dot = profile.navigation.active_dot_size_px.is_some();

    let mut row_scale = 1.0f32;
    let mut icon_scale_factor = 1.0f32;
    let mut lens = None;
    let mut marker = None;
    let mut show_brand = model.show_navigation_brand;
    let mut nav_shadow = None;
    let mut nav_skin = None;

    if let Some(th) = theme {
        accent = th.palette.primary;
        if model.preset_id != BuiltInThemePresetId::ZenMinimal {
            active_bg = th.palette.primary_soft;
        }
        text_color = th.palette.fg.opacity(0.92);
        row_scale = th.ui_density.scale();

        let nav_layer = th.layer_for(twilight_theme::AppearanceLayerScope::Navigation);
        if let Some(fill) = nav_layer.body_fill {
            bg = fill;
        } else if nav_layer.material_mode == twilight_theme::ComponentMaterialMode::Solid {
            bg = th.tokens.color("surface.card");
        } else if nav_layer.material_mode == twilight_theme::ComponentMaterialMode::Frosted {
            bg = th.palette.glass_bg;
        }
        if model.preset_id==BuiltInThemePresetId::TwilightEchoDefault {
            text_color=th.tokens.color("navigation.text");accent=th.tokens.color("navigation.activeText");
            // The source theme uses a separate moving selection surface. A custom
            // solid, frosted or liquid material keeps its own selection material.
            if nav_layer.material_mode==twilight_theme::ComponentMaterialMode::Theme && !th.liquid_glass.navigation_enabled{
                active_bg=if th.tone==twilight_theme::ThemeTone::Dark {th.palette.primary.opacity(0.16)}else{rgb(0xe8e8e8).into()};
            }
            if nav_layer.body_fill.is_none() && nav_layer.material_mode==twilight_theme::ComponentMaterialMode::Theme {bg=rgba(0).into();}
        }
        nav_shadow = nav_layer.effect_shadow.clone();
        if nav_layer.skin_enabled {
            nav_skin = Some(nav_layer.clone());
        }
        (lens, marker) = navigation_glass(th, &nav_layer, nav_glass);
        if marker.is_some() && nav_layer.body_fill.is_none() && !nav_layer.skin_enabled {
            bg = th.tokens.color("surface.card").opacity(0.54);
        }

        if let Some(nav_modes) = &th.runtime.modes.navigation {
            if let Some(sc) = nav_modes.icon_scale {
                icon_scale_factor = match sc {
                    twilight_theme::ThemeIconScale::Sm => 0.85,
                    twilight_theme::ThemeIconScale::Md => 1.0,
                    twilight_theme::ThemeIconScale::Lg => 1.18,
                };
            }
            if let Some(logo) = nav_modes.logo {
                show_brand = logo == twilight_theme::ThemeNavigationLogo::Show;
            }
        }
    }
    let nav_glass_enabled = lens.is_some();
    let rack=model.preset_id==BuiltInThemePresetId::StudioSplit && !rail;
    let tile=model.preset_id==BuiltInThemePresetId::NeonGradient && !rail;
    let stock=theme.is_some_and(|t|matches!(t.selection,twilight_theme::ThemeSelection::Builtin{..}) && t.workshop_runtime.is_none());
    if stock && !nav_glass_enabled && marker.is_none() { match model.preset_id {
        BuiltInThemePresetId::NeonGradient|BuiltInThemePresetId::ObsidianGlass=>bg=gpui::rgba(0).into(),
        BuiltInThemePresetId::AuroraReference if model.theme_mode==ThemeMode::Dark=>bg=gpui::rgba(0x191920f5).into(),
        BuiltInThemePresetId::PaperLight|BuiltInThemePresetId::ZenMinimal if model.theme_mode==ThemeMode::Light=>bg=gpui::rgb(0xfafbfd).into(),
        BuiltInThemePresetId::StudioSplit if model.theme_mode==ThemeMode::Dark=>bg=gpui::rgb(0x101113).into(),_=>{}
    }}
    let rack_label=|label:&'static str|div().w_full().h(px(27.)).pl(px(8.)).flex().items_center().font_family("Cascadia Mono").text_size(px(9.)).text_color(text_color.opacity(0.7)).bg(if text_color.l>0.5{gpui::rgba(0x0e1011df)}else{gpui::rgba(0xf7f8faff)}).child(label);
    let row_height = (geometry.row_height_px * row_scale).max(28.0);
    let child_row_height = (geometry.child_row_height_px * row_scale).max(24.0);
    let icon_px = 18.0 * icon_scale_factor;

    // In the default dark theme the label has its own color, while the selected
    // icon inherits the blue button accent. Workshop rules still apply to the span.
    let body = theme.map_or(14., |t|t.tokens.length("typography.bodySize", model.window.width).as_f32());
    let label = |small: bool| (model.preset_id == BuiltInThemePresetId::TwilightEchoDefault).then(|| {
        let scale = if geometry.style == SideMenuStyle::Compact { 0.85714 } else if small { 0.92857 } else { 1. };
        (body * scale, (model.theme_mode == ThemeMode::Dark).then(|| Hsla::from(rgba(0xe2e8f0e6))))
    });
    let target = crate::navigation_marker::RowBounds::default();
    let mut active_group = None;
    let mut items = Vec::new();
    let nav_list = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .gap(px(if rack{1.}else if tile{8.}else if rail || model.preset_id==BuiltInThemePresetId::AuroraReference{5.}else{SIDE_MENU_NAV_GAP_PX})).when(rack,|d|d.bg(if text_color.l>0.5{gpui::rgb(0x2c3235)}else{gpui::rgb(0xd5d9dc)}));

    if rack { items.push(rack_label("RACK 01 · LIBRARY").into_any_element()); }
    // Split top-level pages vs grouped children.
    let mut rendered_groups: Vec<String> = Vec::new();
    for entry in model.pages.iter().filter(|p| p.visible) {
        if let (Some(group_id), Some(group_title)) = (&entry.group_id, &entry.group_title) {
            if rendered_groups.contains(group_id) {
                continue;
            }
            rendered_groups.push(group_id.clone());
            let is_expanded = model.expanded_groups.iter().any(|g| g == group_id);
            let group_children: Vec<&NavigationPageEntry> = model
                .pages
                .iter()
                .filter(|p| p.visible && p.group_id.as_deref() == Some(group_id.as_str()))
                .collect();
            let contains_active = group_children.iter().any(|p| p.id == model.active_page_id);

            let body = is_expanded.then(|| {
                let mut children_col = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .pt(px(4.0))
                    .pb(px(8.0))
                    .pl(px(geometry.child_indent_px));

                for child in group_children {
                    children_col = children_col.child(render_nav_row(Some(&target),None,keys,
            model.preset_id,
                        gpui::SharedString::from(format!("nav-child-{}", child.id)),
                        &child.title,
                        slot_for_nav_entry(&child.icon, &child.id), child.custom_icon.as_deref(),
                        model.active_page_id == child.id,
                        true,
                        rail,
                        zen_dot,
                        child_row_height,
                        icon_px,
                        profile.navigation.item_radius_px,
                        label(true), label_alpha,
                        text_color,
                        active_bg,
                        hover_bg,
                        accent,
                        ShellAction::SelectPage(child.id.clone()),
                        actions.clone(),
                    ));
                }
                shell_css::surface(children_col, "div", &["menu-children"], NAV)
                    .css_id(&format!("sidebar-group-{group_id}")).into_any_element()
            });
            let (fraction, body) = if let Some((window, cx, _)) = live.as_mut() {
                inline_disclosure(&format!("sidebar-group-{group_id}"), body, model.bar_motion_ms, 0., window, cx)
            } else {
                (if is_expanded { 1. } else { 0. }, body)
            };
            let header = crate::navigation_marker::RowBounds::default();
            let group_btn = render_group_header_row(Some(&header), keys,
                model.preset_id,
                gpui::SharedString::from(format!("nav-group-{group_id}")),
                group_title, group_id, is_expanded, fraction, contains_active, rail,
                row_height, profile.navigation.item_radius_px, label(false), label_alpha,
                text_color, active_bg, hover_bg, accent, actions.clone(),
            );
            if contains_active {
                active_group = Some((header, fraction));
            }
            let group_wrap = div().flex().flex_col().flex_shrink_0().child(group_btn).children(body);
            items.push(shell_css::surface(group_wrap, "div", &["menu-group"], NAV).into_any_element());
        } else {
            items.push(render_nav_row(Some(&target),None,keys,
            model.preset_id,
                gpui::SharedString::from(format!("nav-item-{}", entry.id)),
                &entry.title,
                slot_for_nav_entry(&entry.icon, &entry.id), entry.custom_icon.as_deref(),
                model.active_page_id == entry.id,
                false,
                rail,
                zen_dot,
                row_height,
                icon_px,
                profile.navigation.item_radius_px,
                label(false), label_alpha,
                text_color,
                active_bg,
                hover_bg,
                accent,
                ShellAction::SelectPage(entry.id.clone()),
                actions.clone(),
            ));
        }
    }

    let is_en = model.locale == twilight_core::AppLocale::EnUs;
    if !model.pages.iter().any(|page| page.visible) {
        items.push(render_nav_row(None,None,keys,
            model.preset_id,
            "nav-empty-edit",
            if is_en { "Add Pages" } else { "添加常用页面" },
            ThemeIconSlot::NavigationImport, None,
            false,
            false,
            rail,
            false,
            row_height,
            icon_px,
            profile.navigation.item_radius_px,
            label(false), label_alpha,
            text_color,
            active_bg,
            hover_bg,
            accent,
            ShellAction::OpenNavigationEditor,
            actions.clone(),
        ));
    }

    let populated_widgets = widgets.as_ref().is_some_and(|s| !s.entries.is_empty());
    items.push(SidebarWidgetsView {
        explicit_state: widgets,
        tier: model.bar_motion_ms,
        rail,
        text_color,
        hover_bg,
        accent,
        hairline,
        actions: actions.clone(),
        nova: None,
    }.into_any_element());
    // Measure every button before positioning the surface, but paint the surface behind them.
    let count = items.len();
    let nav_list = nav_list.with_dynamic_prepaint_order(move |_, _| (1..=count).chain([0]).collect())
        .id("side-menu-nav").child(crate::navigation_marker::NavigationMarker {
            row: target, group: active_group, page: model.active_page_id.clone(), full_motion: model.bar_motion_ms > 120,
            fill: active_bg, radius: profile.navigation.item_radius_px,
            glass: marker.map(|lens| (lens, accent.opacity(0.16))),
        }).children(items);
    let mut bottom_pad = 12.0f32.max(geometry.clearance.side_menu_tools_clearance);
    let mut measure = None;
    if let Some((w, cx, bar)) = live && model.custom_layout.is_none() {
        let covered = w.use_keyed_state("sidebar-tools-covered", cx, |_, _| bottom_pad > 12.);
        let bar = bar.filter(|b| b.y < geometry.bounds.bottom() && b.bottom() > geometry.bounds.y);
        bottom_pad = bar.filter(|_| *covered.read(cx)).map_or(12., |b| {
            (geometry.bounds.bottom() - b.y + SIDE_MENU_OVERLAP_GAP_PX).round().max(12.)
        });
        if let Some(bar) = bar {
            measure = Some((ToolInk::default(), bar, covered));
        }
    }
    let ink = measure.as_ref().map(|(ink, _, _)| ink);
    let mut bottom_box = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .px(px(if rail { 8.0 } else { 12.0 }))
        .pb(px(bottom_pad))
        .child(
            div()
                .h(px(1.0))
                .ml(px(if rail { 8. } else { 24. }))
                .mr(px(if rail { 8. } else { 12. }))
                .my(px(12.0))
                .bg(hairline),
        )
        .child(render_nav_row(None,ink,keys,
            model.preset_id,
            "nav-tool-import",
            if is_en { "Import Music" } else { "导入歌曲" },
            ThemeIconSlot::NavigationImport, None,
            false,
            false,
            rail,
            false,
            row_height,
            icon_px,
            profile.navigation.item_radius_px,
            label(true), label_alpha,
            text_color,
            active_bg,
            hover_bg,
            accent,
            ShellAction::OpenImportDialog,
            actions.clone(),
        ))
        .child(div().h(px(2.)).flex_shrink_0())
        .child(render_nav_row(None,ink,keys,
            model.preset_id,
            "nav-tool-edit-pages",
            if is_en { "Edit Pages" } else { "编辑页面" },
            ThemeIconSlot::NavigationLayers, None,
            false,
            false,
            rail,
            false,
            row_height,
            icon_px,
            profile.navigation.item_radius_px,
            label(true), label_alpha,
            text_color,
            active_bg,
            hover_bg,
            accent,
            ShellAction::OpenNavigationEditor,
            actions.clone(),
        ));

    if rack {bottom_box=div().child(rack_label("I/O · SOURCES")).child(bottom_box);}
    if let Some(scan) = &model.scanning_label {
        bottom_box = bottom_box.child(
            div()
                .px(px(12.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(text_color.opacity(0.65))
                .when_some(ink, |d, ink| ink.label(d, scan))
                .child(scan.clone()),
        );
    }

    if let Some((ink, bar, covered)) = measure {
        bottom_box = bottom_box.on_children_prepainted(move |_, w, cx| {
            let overlaps = covers_tools(bar, &ink.0.borrow());
            if *covered.read(cx) != overlaps {
                covered.update(cx, |value, _| *value = overlaps);
                w.request_layout_retry();
            }
        });
    }

    let mut container = div()
        .id("side-menu")
        .relative()
        .occlude()
        .flex()
        .flex_col()
        .w(px(geometry.bounds.width))
        .h(px(geometry.bounds.height))
        .bg(if nav_glass_enabled {
            rgba(0x00000000).into()
        } else {
            bg
        })
        .overflow_hidden();

    let radii = if nav_glass_enabled { ShellCornerRadii::all(GLASS_NAV_RADIUS) } else { geometry.outer_radii };
    container.style().corner_radii = radii.to_gpui_refinement();

    if let Some(shadow) = nav_shadow {
        container = container.shadow(vec![shadow]);
    } else if nav_glass_enabled && let Some(theme) = theme {
        container = container.shadow(theme.palette.glass_shadow.clone());
    }
    if let Some(layer) = nav_skin { container=container.child(twilight_ui::appearance_skin::AppearanceSkin::new(twilight_theme::AppearanceLayerScope::Navigation).layer(layer)); }

    if let Some(lens) = lens {
        container = container.child(lens);
    } else if profile.navigation.right_border_px > 0.0 {
        container = container
            .border_r(px(profile.navigation.right_border_px))
            .border_color(hairline);
    }

    if show_brand {
        container = container.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(56.0))
                .px(px(if rail { 8.0 } else { 16.0 }))
                .gap(px(10.0))
                .border_b_1()
                .border_color(hairline)
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(text_color)
                .child({
                    static BRAND:std::sync::LazyLock<std::sync::Arc<gpui::Image>>=std::sync::LazyLock::new(||std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png,include_bytes!("../../../resources/icon.png").to_vec())));
                    gpui::img(BRAND.clone()).size(px(28.)).object_fit(gpui::ObjectFit::Contain)
                })
                .when(!rail, |this| this.child("Twilight Echo")),
        );
    }

    container = container
        .child(
            shell_css::surface(div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .pt(px(if model.preset_id==BuiltInThemePresetId::AuroraReference{8.}else if rack{10.}else if tile{18.}else if rail{12.}else{16.}))
                .px(px(if tile{8.}else if model.preset_id==BuiltInThemePresetId::AuroraReference{10.}else if rail{8.}else{12.}))
                .child(shell_css::surface(nav_list.overflow_y_scroll().when(!populated_widgets, |d| d.pb(px(8.0))), "div", &["menu-nav"], NAV)),
                "nav", &["menu-items"], NAV),
        )
        .when(!model.appearance_reference_preview, |d| d.child(shell_css::surface(bottom_box, "div", &["menu-bottom"], NAV)));

    let mut classes = vec!["side-menu", "open"];
    if nav_glass_enabled { classes.push("side-menu-liquid"); }
    shell_css::surface(container, "div", &classes, NAV).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::ThemeNavigationStyle;

    #[test]
    fn footer_only_moves_for_content_not_the_unused_row_width() {
        let mut model = ShellViewModel::default();
        model.menu_open = true;
        model.window.height = 720.;
        model.window.has_player_bar = true;
        model.locale = twilight_core::AppLocale::ZhCn;
        for (width, style, expected) in [
            (1496., SideMenuStyle::Expanded, false),
            (1496., SideMenuStyle::Compact, false),
            (1360., SideMenuStyle::Expanded, true),
            (1360., SideMenuStyle::Rail, false),
            (1040., SideMenuStyle::Rail, true),
        ] {
            model.window.width = width;
            model.side_menu_style = style;
            let bar = ShellRect::new((width - 1180.).max(36.) / 2., 634., 1180., 72.);
            let menu = resolve_side_menu_geometry(&model, Some(bar));
            assert_eq!(menu.clearance.side_menu_tools_clearance > 0., expected, "{width} {style:?}");
        }
    }

    #[test]
    fn touching_label_edge_is_not_an_overlap() {
        let labels = [ShellRect::new(60., 645., 52., 22.), ShellRect::new(60., 687., 66., 22.)];
        assert!(!covers_tools(ShellRect::new(126., 634., 1180., 72.), &labels));
        assert!(covers_tools(ShellRect::new(125., 634., 1180., 72.), &labels));
    }

    #[test]
    fn theme_navigation_style_override_updates_side_menu_width() {
        let mut model = ShellViewModel::default();
        model.window.width = 1280.0;
        model.window.height = 800.0;
        model.side_menu_style = SideMenuStyle::Expanded;

        let rail = resolve_side_menu_geometry_with_override(
            &model,
            None,
            Some(side_menu_style_from_theme(ThemeNavigationStyle::Rail)),
        );
        assert_eq!(rail.style, SideMenuStyle::Rail);
        assert!((rail.bounds.width - SIDE_MENU_RAIL_WIDTH_PX).abs() < 0.01);

        let entry_default = SidebarWidgetEntry {
            plugin_id: "com.example.widget".into(),
            widget_id: "mini-stats".into(),
            title: "Listening Stats".into(),
            height_px: 0.0,
            body: SidebarWidgetKind::Command {
                command: Some("stats.open".into()),
                description: None,
            },
        };
        assert_eq!(entry_default.flyout_key(), "com.example.widget:mini-stats");
        assert_eq!(
            entry_default.clamped_height_px(),
            SIDEBAR_WIDGET_DEFAULT_HEIGHT_PX
        );

        let entry_clamped = SidebarWidgetEntry {
            height_px: 900.0,
            ..entry_default.clone()
        };
        assert_eq!(entry_clamped.clamped_height_px(), SIDEBAR_WIDGET_MAX_HEIGHT_PX);

        let entry_min = SidebarWidgetEntry {
            height_px: 12.0,
            ..entry_default
        };
        assert_eq!(entry_min.clamped_height_px(), SIDEBAR_WIDGET_MIN_HEIGHT_PX);

        let compact = resolve_side_menu_geometry_with_override(
            &model,
            None,
            Some(side_menu_style_from_theme(ThemeNavigationStyle::Compact)),
        );
        assert_eq!(compact.style, SideMenuStyle::Compact);
        assert!((compact.bounds.width - SIDE_MENU_COMPACT_WIDTH_PX).abs() < 0.01);
    }
}
