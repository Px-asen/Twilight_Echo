//! Customizable 4x4 `ThemeShellLayout` grid solver and built-in preset structural shell profiles.

use crate::metrics::{
    BREAKPOINT_SHELL_COMPACT_PX, ShellCornerRadii, ShellRect, ShellSize,
    TITLEBAR_MIN_CUSTOM_HEIGHT_PX, WINDOW_SURFACE_INSET_PX, WINDOW_SURFACE_RADIUS_PX,
};
use crate::player_bar::PlayerBarMode;
use serde::{Deserialize, Serialize};
use twilight_theme::layout::{
    MAX_GRID_TRACKS, ResolvedThemeShellLayout, ThemeShellGrid, ThemeShellLayout,
    ThemeShellNavigationMode, ThemeShellSlotId, ThemeShellTrackId,
};
use twilight_theme::presets::BuiltInThemePresetId;

/// Chamfered polygon geometry in Neon Synthwave (`neon-gradient.css`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChamferSpec {
    pub card_cut_px: f32,
    pub tile_cut_px: f32,
    pub slant_skew_px: f32,
}

/// Structural navigation appearance overrides driven by built-in theme preset CSS layouts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PresetNavigationStructure {
    pub top_inset_px: Option<f32>,
    pub bottom_inset_px: Option<f32>,
    pub outer_radii: ShellCornerRadii,
    pub right_border_px: f32,
    pub backdrop_blur_px: f32,
    pub backdrop_saturation: f32,
    pub has_shadow: bool,
    pub item_height_px: f32,
    pub item_radius_px: f32,
    pub vertical_tile_items: bool,
    pub tile_min_height_px: Option<f32>,
    pub chamfer_cut_px: f32,
    pub active_pill_width_px: f32,
    pub active_dot_size_px: Option<f32>,
    pub studio_rack_headers: bool,
}

/// Complete structural layout characterization for each of the 8 built-in theme presets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PresetShellProfile {
    pub preset_id: BuiltInThemePresetId,
    pub layout_key: &'static str,
    pub style_label: &'static str,
    pub default_player_bar_mode: PlayerBarMode,
    pub use_liquid_glass_chrome: bool,
    pub default_rail_navigation: bool,
    pub content_max_width_px: Option<f32>,
    pub navigation: PresetNavigationStructure,
    pub chamfer: Option<ChamferSpec>,
}

/// Resolves exact structural shell characteristics for every built-in preset (`assets/theme-layouts/*.css` + `bohr.css`).
pub fn resolve_preset_shell_profile(preset_id: BuiltInThemePresetId) -> PresetShellProfile {
    match preset_id {
        BuiltInThemePresetId::TwilightEchoDefault => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Bohr Floating Shell",
            default_player_bar_mode: PlayerBarMode::Standard,
            use_liquid_glass_chrome: true,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: None,
                bottom_inset_px: None,
                outer_radii: ShellCornerRadii {
                    top_left: 0.0,
                    top_right: 0.0,
                    bottom_right: 0.0,
                    bottom_left: 0.0,
                },
                right_border_px: 0.0,
                backdrop_blur_px: 24.0,
                backdrop_saturation: 1.24,
                has_shadow: false,
                item_height_px: 40.0,
                item_radius_px: 10.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 2.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: None,
        },
        BuiltInThemePresetId::AuroraReference => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Aurora Archive",
            default_player_bar_mode: PlayerBarMode::Compact,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: Some(40.0),
                bottom_inset_px: Some(0.),
                outer_radii: ShellCornerRadii::zero(),
                right_border_px: 1.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.0,
                has_shadow: false,
                item_height_px: 40.0,
                item_radius_px: 8.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 0.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: None,
        },
        // The mounted App's shell rules override the theme demo's standalone rail.
        BuiltInThemePresetId::ObsidianGlass => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Obsidian Night Harbor",
            default_player_bar_mode: PlayerBarMode::Compact,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: Some(44.),
                bottom_inset_px: Some(4.),
                outer_radii: ShellCornerRadii {
                    top_left: 8.0,
                    top_right: 0.0,
                    bottom_right: 0.0,
                    bottom_left: 8.0,
                },
                right_border_px: 0.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.40,
                has_shadow: false,
                item_height_px: 45.0,
                item_radius_px: 13.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 3.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: None,
        },
        // Sound Field uses the mounted shell rail around its own session sidebar.
        BuiltInThemePresetId::PaperLight => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Paper Sound Field",
            default_player_bar_mode: PlayerBarMode::Compact,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: Some(44.),
                bottom_inset_px: Some(4.),
                outer_radii: ShellCornerRadii {
                    top_left: 8.0,
                    top_right: 0.0,
                    bottom_right: 0.0,
                    bottom_left: 8.0,
                },
                right_border_px: 0.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.40,
                has_shadow: false,
                item_height_px: 45.0,
                item_radius_px: 13.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 3.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: None,
        },
        BuiltInThemePresetId::NeonGradient => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Neon Synthwave Arcade",
            default_player_bar_mode: PlayerBarMode::Standard,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: None,
                bottom_inset_px: None,
                outer_radii: ShellCornerRadii::zero(),
                right_border_px: 1.0,
                backdrop_blur_px: 20.0,
                backdrop_saturation: 1.35,
                has_shadow: true,
                item_height_px: 62.0,
                item_radius_px: 0.0,
                vertical_tile_items: true,
                tile_min_height_px: Some(62.0),
                chamfer_cut_px: 12.0,
                active_pill_width_px: 2.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: Some(ChamferSpec {
                card_cut_px: 22.0,
                tile_cut_px: 12.0,
                slant_skew_px: 12.0,
            }),
        },
        BuiltInThemePresetId::StudioSplit => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Studio Split DAW Rack",
            default_player_bar_mode: PlayerBarMode::Standard,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: None,
                bottom_inset_px: None,
                outer_radii: ShellCornerRadii::zero(),
                right_border_px: 1.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.0,
                has_shadow: false,
                item_height_px: 34.0,
                item_radius_px: 0.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 7.0,
                active_dot_size_px: None,
                studio_rack_headers: true,
            },
            chamfer: None,
        },
        BuiltInThemePresetId::ZenMinimal => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Zen Minimal Gallery",
            default_player_bar_mode: PlayerBarMode::Standard,
            use_liquid_glass_chrome: false,
            default_rail_navigation: true,
            content_max_width_px: Some(900.0),
            navigation: PresetNavigationStructure {
                top_inset_px: None,
                bottom_inset_px: None,
                outer_radii: ShellCornerRadii::zero(),
                right_border_px: 0.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.0,
                has_shadow: false,
                item_height_px: 40.0,
                item_radius_px: 0.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 0.0,
                active_dot_size_px: Some(3.0),
                studio_rack_headers: false,
            },
            chamfer: None,
        },
        // Flat poster: opaque square-cornered chrome, a thick accent bar, no glass.
        BuiltInThemePresetId::FlatPoster => PresetShellProfile {
            preset_id,
            layout_key: preset_id.layout_key(),
            style_label: "Flat Poster",
            default_player_bar_mode: PlayerBarMode::Standard,
            use_liquid_glass_chrome: false,
            default_rail_navigation: false,
            content_max_width_px: None,
            navigation: PresetNavigationStructure {
                top_inset_px: None,
                bottom_inset_px: None,
                outer_radii: ShellCornerRadii::zero(),
                right_border_px: 0.0,
                backdrop_blur_px: 0.0,
                backdrop_saturation: 1.0,
                has_shadow: false,
                item_height_px: 40.0,
                item_radius_px: 2.0,
                vertical_tile_items: false,
                tile_min_height_px: None,
                chamfer_cut_px: 0.0,
                active_pill_width_px: 4.0,
                active_dot_size_px: None,
                studio_rack_headers: false,
            },
            chamfer: None,
        },
    }
}

/// Intrinsic track sizes passed into `ThemeShellGrid` solving (widths for cols, heights for rows).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShellGridSlotSizes {
    pub titlebar_height: f32,
    pub navigation_width: f32,
    pub navigation_open: bool,
    pub playerbar_height: f32,
    pub playerbar_visible: bool,
    pub immersive: bool,
}

impl Default for ShellGridSlotSizes {
    fn default() -> Self {
        Self {
            titlebar_height: 40.0,
            navigation_width: 224.0,
            navigation_open: true,
            playerbar_height: 72.15,
            playerbar_visible: true,
            immersive: false,
        }
    }
}

/// Resolved 1D track span `(start_px, size_px)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackSpan {
    pub start: f32,
    pub size: f32,
}

impl TrackSpan {
    pub fn end(&self) -> f32 {
        self.start + self.size
    }
}

/// Solved custom shell grid geometry with inset content & temporary mobile navigation behavior.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedShellGrid {
    pub resolved: ResolvedThemeShellLayout,
    pub columns: Vec<TrackSpan>,
    pub rows: Vec<TrackSpan>,
    pub title_bar: ShellRect,
    pub navigation: Option<ShellRect>,
    pub navigation_is_temporary_overlay: bool,
    pub content: ShellRect,
    pub content_radii: ShellCornerRadii,
    pub player_bar: Option<ShellRect>,
}

/// Returns `(min_px, flex_weight)` for any `ThemeShellTrackId`.
pub fn track_sizing_params(track: ThemeShellTrackId, intrinsic_px: f32) -> (f32, Option<f32>) {
    match track {
        ThemeShellTrackId::Auto => (intrinsic_px.max(0.0), None),
        ThemeShellTrackId::Content => (intrinsic_px.max(0.0), None),
        ThemeShellTrackId::Narrow => (56.0, Some(0.45)),
        ThemeShellTrackId::Standard => (164.0, Some(0.9)),
        ThemeShellTrackId::Wide => (240.0, Some(1.5)),
        ThemeShellTrackId::Fill => (0.0, Some(1.0)),
        ThemeShellTrackId::Double => (0.0, Some(2.0)),
    }
}

/// Solves CSS-grid 1D track sizing up to `MAX_GRID_TRACKS` (`minmax(...)`, `fr`, `auto`, `max-content`).
pub fn solve_axis_tracks(
    tracks: &[ThemeShellTrackId],
    total_px: f32,
    intrinsic_sizes: &[f32],
) -> Vec<TrackSpan> {
    let count = tracks.len().min(MAX_GRID_TRACKS);
    if count == 0 {
        return Vec::new();
    }
    let available = total_px.max(0.0);

    let mut base_min = vec![0.0f32; count];
    let mut flex = vec![None; count];
    for i in 0..count {
        let intrinsic = intrinsic_sizes.get(i).copied().unwrap_or(0.0);
        let (min_px, weight) = track_sizing_params(tracks[i], intrinsic);
        base_min[i] = min_px;
        flex[i] = weight;
    }

    let fixed_or_min_sum: f32 = base_min.iter().sum();
    let mut sizes = base_min.clone();
    let mut remaining = (available - fixed_or_min_sum).max(0.0);

    let has_flex = flex.iter().any(|w| w.is_some());
    if has_flex && remaining > 0.0 {
        // Freeze flexible tracks whose `min_px` already meets/exceeds their proportional share.
        let mut frozen = vec![false; count];
        loop {
            let mut active_weight = 0.0f32;
            for i in 0..count {
                if !frozen[i] {
                    if let Some(w) = flex[i] {
                        active_weight += w;
                    }
                }
            }
            if active_weight <= f32::EPSILON {
                break;
            }
            let total_pool: f32 = remaining
                + (0..count)
                    .filter(|&i| !frozen[i] && flex[i].is_some())
                    .map(|i| sizes[i])
                    .sum::<f32>();
            let px_per_fr = total_pool / active_weight;

            let mut froze_any = false;
            for i in 0..count {
                if frozen[i] {
                    continue;
                }
                if let Some(w) = flex[i] {
                    let target = w * px_per_fr;
                    if base_min[i] >= target {
                        frozen[i] = true;
                        froze_any = true;
                    }
                }
            }
            if !froze_any {
                for i in 0..count {
                    if !frozen[i] {
                        if let Some(w) = flex[i] {
                            sizes[i] = (w * px_per_fr).max(base_min[i]);
                        }
                    }
                }
                remaining = 0.0;
                break;
            }
        }
        let _ = remaining;
    } else if !has_flex && remaining > 0.0 {
        // When no track specifies an `fr` weight, CSS Grid distributes extra space across `auto` tracks.
        let auto_indices: Vec<usize> = (0..count)
            .filter(|&i| tracks[i] == ThemeShellTrackId::Auto)
            .collect();
        if !auto_indices.is_empty() {
            let extra = remaining / auto_indices.len() as f32;
            for idx in auto_indices {
                sizes[idx] += extra;
            }
        }
    }

    let mut spans = Vec::with_capacity(count);
    let mut cursor = 0.0f32;
    for s in sizes {
        spans.push(TrackSpan {
            start: cursor,
            size: s,
        });
        cursor += s;
    }
    spans
}

fn slot_rect(
    placement: twilight_theme::layout::ShellSlotPlacement,
    cols: &[TrackSpan],
    rows: &[TrackSpan],
) -> ShellRect {
    let x = cols
        .get(placement.col_start)
        .map(|c| c.start)
        .unwrap_or(0.0);
    let right = cols
        .get(placement.col_end.saturating_sub(1))
        .map(TrackSpan::end)
        .unwrap_or(x);
    let y = rows
        .get(placement.row_start)
        .map(|r| r.start)
        .unwrap_or(0.0);
    let bottom = rows
        .get(placement.row_end.saturating_sub(1))
        .map(TrackSpan::end)
        .unwrap_or(y);
    ShellRect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

fn estimate_intrinsic_track_size(
    grid: &ThemeShellGrid,
    axis_is_col: bool,
    index: usize,
    nav_mode: ThemeShellNavigationMode,
    slot_sizes: &ShellGridSlotSizes,
) -> f32 {
    let mut max_size = 0.0f32;
    for (r, row) in grid.areas.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let matches_idx = if axis_is_col { c == index } else { r == index };
            if !matches_idx {
                continue;
            }
            if let twilight_theme::layout::ThemeShellGridArea::Slot(slot) = cell {
                let candidate = match (axis_is_col, slot) {
                    (false, ThemeShellSlotId::TitleBar) => slot_sizes
                        .titlebar_height
                        .max(TITLEBAR_MIN_CUSTOM_HEIGHT_PX),
                    (true, ThemeShellSlotId::Navigation) => {
                        if nav_mode == ThemeShellNavigationMode::Hidden {
                            0.0
                        } else if nav_mode == ThemeShellNavigationMode::Persistent
                            || slot_sizes.navigation_open
                        {
                            slot_sizes.navigation_width
                        } else {
                            0.0
                        }
                    }
                    (false, ThemeShellSlotId::PlayerBar) => {
                        if slot_sizes.playerbar_visible {
                            slot_sizes.playerbar_height
                        } else {
                            0.0
                        }
                    }
                    _ => 0.0,
                };
                max_size = max_size.max(candidate);
            }
        }
    }
    max_size
}

/// Solves a complete custom `ThemeShellLayout` into concrete window pixel boxes.
pub fn solve_shell_layout_grid(
    layout: &ThemeShellLayout,
    viewport: ShellSize,
    slot_sizes: ShellGridSlotSizes,
) -> Option<SolvedShellGrid> {
    let is_compact = viewport.width <= BREAKPOINT_SHELL_COMPACT_PX;
    let resolved = layout.resolve_for_breakpoint(is_compact)?;

    let col_intrinsics: Vec<f32> = (0..resolved.grid.columns.len())
        .map(|c| {
            estimate_intrinsic_track_size(
                &resolved.grid,
                true,
                c,
                resolved.navigation_mode,
                &slot_sizes,
            )
        })
        .collect();
    let row_intrinsics: Vec<f32> = (0..resolved.grid.rows.len())
        .map(|r| {
            estimate_intrinsic_track_size(
                &resolved.grid,
                false,
                r,
                resolved.navigation_mode,
                &slot_sizes,
            )
        })
        .collect();

    let columns = solve_axis_tracks(&resolved.grid.columns, viewport.width, &col_intrinsics);
    let rows = solve_axis_tracks(&resolved.grid.rows, viewport.height, &row_intrinsics);

    let title_bar = slot_rect(resolved.title_bar, &columns, &rows);
    let raw_content = slot_rect(resolved.content, &columns, &rows);
    let inset = if slot_sizes.immersive {
        0.0
    } else {
        WINDOW_SURFACE_INSET_PX
    };
    let content = ShellRect::new(
        raw_content.x + inset,
        raw_content.y + inset,
        (raw_content.width - inset * 2.0).max(0.0),
        (raw_content.height - inset * 2.0).max(0.0),
    );
    let content_radii = if slot_sizes.immersive {
        ShellCornerRadii::zero()
    } else {
        ShellCornerRadii::all(WINDOW_SURFACE_RADIUS_PX)
    };

    let nav_hidden_by_compact = is_compact
        && resolved.navigation_mode != ThemeShellNavigationMode::Hidden
        && !slot_sizes.navigation_open;
    let navigation_is_temporary_overlay = !slot_sizes.immersive
        && slot_sizes.navigation_open
        && ((is_compact && resolved.navigation_mode != ThemeShellNavigationMode::Hidden)
            || resolved.navigation_mode == ThemeShellNavigationMode::Hidden);

    let navigation = if !resolved.show_navigation || nav_hidden_by_compact {
        if navigation_is_temporary_overlay {
            let y = title_bar.height.max(TITLEBAR_MIN_CUSTOM_HEIGHT_PX);
            Some(ShellRect::new(
                inset,
                y,
                slot_sizes.navigation_width,
                (viewport.height - y).max(0.0),
            ))
        } else {
            None
        }
    } else {
        resolved.navigation.map(|placement| {
            let mut r = slot_rect(placement, &columns, &rows);
            if !slot_sizes.immersive {
                r = ShellRect::new(
                    r.x + inset,
                    r.y + inset,
                    (r.width - inset).max(0.0),
                    (r.height - inset * 2.0).max(0.0),
                );
            }
            r
        })
    };

    let player_bar = if resolved.show_player_bar && slot_sizes.playerbar_visible {
        resolved
            .player_bar
            .map(|placement| slot_rect(placement, &columns, &rows))
    } else {
        None
    };

    Some(SolvedShellGrid {
        resolved,
        columns,
        rows,
        title_bar,
        navigation,
        navigation_is_temporary_overlay,
        content,
        content_radii,
        player_bar,
    })
}
