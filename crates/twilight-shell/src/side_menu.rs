//! SideMenu geometry, cubic-bezier easing, tree stem hierarchy, and playbar overlap clearance.

use crate::metrics::{
    BREAKPOINT_NAVIGATION_DRAWER_PX, ShellCornerRadii, ShellRect, WINDOW_CONTENT_TOP_PX,
    WINDOW_SURFACE_INSET_PX, WINDOW_SURFACE_RADIUS_PX,
};
use crate::shell_grid::resolve_preset_shell_profile;
use crate::view_model::{NavigationPageEntry, ShellAction, ShellActions, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, Hsla, MouseButton, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::ThemeMode;
use twilight_theme::presets::BuiltInThemePresetId;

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
        tool_content_rects.iter().any(|content_rect| {
            content_rect.is_non_empty()
                && player_rect.x < content_rect.right() + SIDE_MENU_OVERLAP_GAP_PX
                && player_rect.right() > content_rect.x - SIDE_MENU_OVERLAP_GAP_PX
        })
    } else {
        overlaps_horizontally
    };

    let side_menu_tools_clearance = if overlaps_tool_content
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

/// Computes `SideMenu` bounds taking preset overrides, drawer breakpoint (`900px`), and clearance into account.
pub fn resolve_side_menu_geometry(
    model: &ShellViewModel,
    player_bar_surface_rect: Option<ShellRect>,
) -> SideMenuGeometry {
    let vw = model.window.width.max(1.0);
    let vh = model.window.height.max(1.0);
    let profile = resolve_preset_shell_profile(model.preset_id);
    let style =
        if profile.default_rail_navigation && model.side_menu_style == SideMenuStyle::Expanded {
            SideMenuStyle::Rail
        } else {
            model.side_menu_style
        };
    let width = style.width_px(vw, 14.0);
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
    let left = if !is_custom {
        WINDOW_SURFACE_INSET_PX
    } else {
        0.0
    };
    let natural_rect = ShellRect::new(left, top, width, (vh - top - natural_bottom_inset).max(0.0));

    let sample_tool_content = ShellRect::new(left + 12.0, vh - 80.0, (width - 24.0).max(0.0), 40.0);
    let clearance = compute_side_menu_clearance(
        vh,
        model.menu_open && !model.window.immersive,
        model.window.has_player_bar,
        model.window.player_bar_hidden_flag,
        is_custom,
        natural_rect,
        player_bar_surface_rect,
        &[sample_tool_content],
    );

    let final_bottom = natural_bottom_inset.max(clearance.side_menu_bottom_offset);
    let bounds = ShellRect::new(left, top, width, (vh - top - final_bottom).max(0.0));

    let outer_radii = if !is_custom
        && matches!(
            model.preset_id,
            BuiltInThemePresetId::ObsidianGlass | BuiltInThemePresetId::PaperLight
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
    let bg = if model.preset_id == BuiltInThemePresetId::ZenMinimal {
        rgba(0x00000000).into()
    } else if model.liquid_glass_chrome {
        if dark {
            rgba(0x16181db8).into()
        } else {
            rgba(0xffffffb8).into()
        }
    } else if dark {
        rgba(0x191b22eb).into()
    } else {
        rgba(0xf9fafceb).into()
    };
    let text: Hsla = if dark {
        rgb(0xe2e8f0).into()
    } else {
        rgb(0x334155).into()
    };
    let active_bg: Hsla = if model.preset_id == BuiltInThemePresetId::ZenMinimal {
        rgba(0x00000000).into()
    } else if dark {
        rgba(0xffffff1a).into()
    } else {
        rgba(0x7c4dff1a).into()
    };
    let hover_bg: Hsla = if dark {
        rgba(0xffffff10).into()
    } else {
        rgba(0x0f172a0d).into()
    };
    let accent: Hsla = if dark {
        rgb(0xa885f7).into()
    } else {
        rgb(0x7c4dff).into()
    };
    let hairline: Hsla = if dark {
        rgba(0xffffff1a).into()
    } else {
        rgba(0x0f172a18).into()
    };
    (bg, text, active_bg, hover_bg, accent, hairline)
}

fn render_nav_row(
    id: impl Into<gpui::ElementId>,
    title: &str,
    icon_text: &str,
    active: bool,
    is_child: bool,
    rail: bool,
    zen_dot: bool,
    row_height: f32,
    item_radius: f32,
    text_color: Hsla,
    active_bg: Hsla,
    hover_bg: Hsla,
    accent: Hsla,
    on_click_action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let mut row = div()
        .id(id.into())
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(row_height))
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
        .bg(if active {
            active_bg
        } else {
            rgba(0x00000000).into()
        })
        .text_color(if active { accent } else { text_color })
        .cursor_pointer()
        .hover(move |s| if active { s } else { s.bg(hover_bg) })
        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
            actions.dispatch(&on_click_action);
        });

    if rail {
        row = row.justify_center();
    }

    if active && !zen_dot {
        row = row.child(
            div()
                .absolute()
                .left(px(2.0))
                .top(px(10.0))
                .bottom(px(10.0))
                .w(px(2.0))
                .rounded(px(2.0))
                .bg(accent),
        );
    } else if active && zen_dot {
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
                .w(px(22.0))
                .h(px(22.0))
                .flex_shrink_0()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon_text.to_string()),
        );
    }

    if !rail {
        row = row.child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_size(px(if is_child { 13.0 } else { 14.0 }))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .child(title.to_string()),
        );
    }

    row.into_any_element()
}

/// Renders the exact `SideMenu` column with groups, tree stems, tool actions, and bottom clearance.
pub fn render_side_menu(
    model: &ShellViewModel,
    geometry: &SideMenuGeometry,
    actions: &ShellActions,
) -> AnyElement {
    let profile = resolve_preset_shell_profile(model.preset_id);
    let (bg, text_color, active_bg, hover_bg, accent, hairline) = nav_palette(model);
    let rail = geometry.style == SideMenuStyle::Rail;
    let zen_dot = profile.navigation.active_dot_size_px.is_some();

    let mut nav_list = div()
        .id("side-menu-nav")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .gap(px(if rail { 5.0 } else { SIDE_MENU_NAV_GAP_PX }));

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

            let group_btn = render_nav_row(
                gpui::SharedString::from(format!("nav-group-{group_id}")),
                group_title,
                if is_expanded { "v" } else { ">" },
                !is_expanded && contains_active,
                false,
                rail,
                zen_dot,
                geometry.row_height_px,
                profile.navigation.item_radius_px,
                text_color,
                active_bg,
                hover_bg,
                accent,
                ShellAction::ToggleGroup(group_id.clone()),
                actions.clone(),
            );

            let mut group_wrap = div().flex().flex_col().child(group_btn);
            if is_expanded {
                let mut children_col = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .py(px(4.0))
                    .pl(px(geometry.child_indent_px));

                // Vertical tree stem line (`left: 23px` / `28px` / `5px`, `top: 8px`, `bottom: 12px`).
                children_col = children_col.child(
                    div()
                        .absolute()
                        .left(px(geometry.tree_stem_left_px))
                        .top(px(8.0))
                        .bottom(px(12.0))
                        .w(px(SIDE_MENU_TREE_STEM_WIDTH_PX))
                        .bg(hairline),
                );

                for child in group_children {
                    children_col = children_col.child(render_nav_row(
                        gpui::SharedString::from(format!("nav-child-{}", child.id)),
                        &child.title,
                        child
                            .title
                            .chars()
                            .next()
                            .unwrap_or('*')
                            .to_string()
                            .as_str(),
                        model.active_page_id == child.id,
                        true,
                        rail,
                        zen_dot,
                        geometry.child_row_height_px,
                        profile.navigation.item_radius_px,
                        text_color,
                        active_bg,
                        hover_bg,
                        accent,
                        ShellAction::SelectPage(child.id.clone()),
                        actions.clone(),
                    ));
                }
                group_wrap = group_wrap.child(children_col);
            }
            nav_list = nav_list.child(group_wrap);
        } else {
            let short = entry
                .title
                .chars()
                .next()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "*".to_string());
            nav_list = nav_list.child(render_nav_row(
                gpui::SharedString::from(format!("nav-item-{}", entry.id)),
                &entry.title,
                &short,
                model.active_page_id == entry.id,
                false,
                rail,
                zen_dot,
                geometry.row_height_px,
                profile.navigation.item_radius_px,
                text_color,
                active_bg,
                hover_bg,
                accent,
                ShellAction::SelectPage(entry.id.clone()),
                actions.clone(),
            ));
        }
    }

    let bottom_pad = 12.0f32.max(geometry.clearance.side_menu_tools_clearance);
    let mut bottom_box = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .px(px(if rail { 8.0 } else { 12.0 }))
        .pb(px(bottom_pad))
        .child(
            div()
                .h(px(1.0))
                .mx(px(if rail { 8.0 } else { 12.0 }))
                .my(px(12.0))
                .bg(hairline),
        )
        .child(render_nav_row(
            "nav-tool-import",
            "Import",
            "+",
            false,
            false,
            rail,
            false,
            geometry.row_height_px,
            profile.navigation.item_radius_px,
            text_color.opacity(0.8),
            active_bg,
            hover_bg,
            accent,
            ShellAction::OpenImportDialog,
            actions.clone(),
        ))
        .child(render_nav_row(
            "nav-tool-edit-pages",
            "Edit Pages",
            "/",
            false,
            false,
            rail,
            false,
            geometry.row_height_px,
            profile.navigation.item_radius_px,
            text_color.opacity(0.8),
            active_bg,
            hover_bg,
            accent,
            ShellAction::OpenNavigationEditor,
            actions.clone(),
        ));

    if let Some(scan) = &model.scanning_label {
        bottom_box = bottom_box.child(
            div()
                .px(px(12.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(text_color.opacity(0.65))
                .child(scan.clone()),
        );
    }

    let mut container = div()
        .id("side-menu")
        .occlude()
        .flex()
        .flex_col()
        .w(px(geometry.bounds.width))
        .h(px(geometry.bounds.height))
        .bg(bg)
        .overflow_hidden();

    container.style().corner_radii = geometry.outer_radii.to_gpui_refinement();

    if profile.navigation.right_border_px > 0.0 {
        container = container
            .border_r(px(profile.navigation.right_border_px))
            .border_color(hairline);
    }

    if model.show_navigation_brand {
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
                .child(div().w(px(28.0)).h(px(28.0)).rounded(px(6.0)).bg(accent))
                .when(!rail, |this| this.child("Twilight Echo")),
        );
    }

    container = container
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .pt(px(if rail { 12.0 } else { 16.0 }))
                .px(px(if rail { 8.0 } else { 12.0 }))
                .child(nav_list),
        )
        .child(bottom_box);

    container.into_any_element()
}
