//! Customizable 4x4 Theme Shell Layout grid validator, resolver, and CSS emitter (`src/shared/themeLayout.ts`).

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximum number of columns or rows in a shell layout grid.
pub const MAX_GRID_TRACKS: usize = 4;

/// Managed DOM data attributes written when a custom shell layout is active.
pub const THEME_SHELL_MANAGED_DATA_ATTRIBUTES: &[&str] =
    &["data-te-shell-layout", "data-te-shell-navigation"];

/// Four top-level UI regions assignable in a `ThemeShellGrid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeShellSlotId {
    TitleBar,
    Navigation,
    Content,
    PlayerBar,
}

impl ThemeShellSlotId {
    /// Returns the camelCase wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TitleBar => "titleBar",
            Self::Navigation => "navigation",
            Self::Content => "content",
            Self::PlayerBar => "playerBar",
        }
    }

    /// Parses a string into `ThemeShellSlotId`.
    pub fn from_str_id(value: &str) -> Option<Self> {
        match value {
            "titleBar" => Some(Self::TitleBar),
            "navigation" => Some(Self::Navigation),
            "content" => Some(Self::Content),
            "playerBar" => Some(Self::PlayerBar),
            _ => None,
        }
    }
}

/// Ordered array of all 4 shell slot identifiers.
pub const THEME_SHELL_SLOT_IDS: &[ThemeShellSlotId] = &[
    ThemeShellSlotId::TitleBar,
    ThemeShellSlotId::Navigation,
    ThemeShellSlotId::Content,
    ThemeShellSlotId::PlayerBar,
];

/// Track sizing presets allowed in `columns` and `rows` of a `ThemeShellGrid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeShellTrackId {
    Auto,
    Content,
    Narrow,
    Standard,
    Wide,
    Fill,
    Double,
}

impl ThemeShellTrackId {
    /// Returns the track preset name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Content => "content",
            Self::Narrow => "narrow",
            Self::Standard => "standard",
            Self::Wide => "wide",
            Self::Fill => "fill",
            Self::Double => "double",
        }
    }

    /// Returns the exact CSS Grid track sizing string (`SHELL_TRACK_CSS`).
    pub const fn css_track(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Content => "max-content",
            Self::Narrow => "minmax(56px, 0.45fr)",
            Self::Standard => "minmax(164px, 0.9fr)",
            Self::Wide => "minmax(240px, 1.5fr)",
            Self::Fill => "minmax(0, 1fr)",
            Self::Double => "minmax(0, 2fr)",
        }
    }

    /// Parses a string into `ThemeShellTrackId`.
    pub fn from_str_id(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "content" => Some(Self::Content),
            "narrow" => Some(Self::Narrow),
            "standard" => Some(Self::Standard),
            "wide" => Some(Self::Wide),
            "fill" => Some(Self::Fill),
            "double" => Some(Self::Double),
            _ => None,
        }
    }
}

/// Ordered array of all 7 supported track sizing tokens.
pub const THEME_SHELL_TRACK_IDS: &[ThemeShellTrackId] = &[
    ThemeShellTrackId::Auto,
    ThemeShellTrackId::Content,
    ThemeShellTrackId::Narrow,
    ThemeShellTrackId::Standard,
    ThemeShellTrackId::Wide,
    ThemeShellTrackId::Fill,
    ThemeShellTrackId::Double,
];

/// Navigation sidebar drawer mode when a custom shell layout is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeShellNavigationMode {
    #[default]
    Toggle,
    Persistent,
    Hidden,
}

impl ThemeShellNavigationMode {
    /// Returns the attribute string (`"toggle"`, `"persistent"`, or `"hidden"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Persistent => "persistent",
            Self::Hidden => "hidden",
        }
    }

    /// Parses a string into `ThemeShellNavigationMode`.
    pub fn from_str_id(value: &str) -> Option<Self> {
        match value {
            "toggle" => Some(Self::Toggle),
            "persistent" => Some(Self::Persistent),
            "hidden" => Some(Self::Hidden),
            _ => None,
        }
    }
}

/// Single cell inside `ThemeShellGrid::areas` (`"."` or a `ThemeShellSlotId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeShellGridArea {
    Slot(ThemeShellSlotId),
    Empty,
}

impl ThemeShellGridArea {
    /// Returns `"."` for empty cells or the slot identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slot(slot) => slot.as_str(),
            Self::Empty => ".",
        }
    }
}

impl Serialize for ThemeShellGridArea {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ThemeShellGridArea {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if raw == "." {
            return Ok(Self::Empty);
        }
        ThemeShellSlotId::from_str_id(&raw)
            .map(Self::Slot)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown shell grid area: {raw}")))
    }
}

/// Rectangular 2D CSS-grid-style shell arrangement (at most 4x4 tracks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeShellGrid {
    pub columns: Vec<ThemeShellTrackId>,
    pub rows: Vec<ThemeShellTrackId>,
    pub areas: Vec<Vec<ThemeShellGridArea>>,
}

/// Resolved grid coordinates `(row_start..row_end, col_start..col_end)` (0-based, exclusive end).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellSlotPlacement {
    pub row_start: usize,
    pub row_end: usize,
    pub col_start: usize,
    pub col_end: usize,
}

impl ThemeShellGrid {
    /// Computes the rectangular placement bounds for `slot` if present and rectangular.
    pub fn slot_placement(&self, slot: ThemeShellSlotId) -> Option<ShellSlotPlacement> {
        let mut coords = Vec::new();
        for (r, row) in self.areas.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if *cell == ThemeShellGridArea::Slot(slot) {
                    coords.push((r, c));
                }
            }
        }
        if coords.is_empty() {
            return None;
        }
        let first_row = coords.iter().map(|&(r, _)| r).min()?;
        let last_row = coords.iter().map(|&(r, _)| r).max()?;
        let first_col = coords.iter().map(|&(_, c)| c).min()?;
        let last_col = coords.iter().map(|&(_, c)| c).max()?;
        for row in &self.areas[first_row..=last_row] {
            for cell in row.get(first_col..=last_col)? {
                if *cell != ThemeShellGridArea::Slot(slot) {
                    return None;
                }
            }
        }
        Some(ShellSlotPlacement {
            row_start: first_row,
            row_end: last_row + 1,
            col_start: first_col,
            col_end: last_col + 1,
        })
    }

    /// Returns true if every track list is 1..=4, matrix dimensions match, required slots
    /// (`titleBar`, `content`) are present, and all occupied slots are contiguous rectangles.
    pub fn is_valid(&self) -> bool {
        if self.columns.is_empty()
            || self.columns.len() > MAX_GRID_TRACKS
            || self.rows.is_empty()
            || self.rows.len() > MAX_GRID_TRACKS
            || self.areas.len() != self.rows.len()
            || self.areas.iter().any(|row| row.len() != self.columns.len())
        {
            return false;
        }
        if self.slot_placement(ThemeShellSlotId::TitleBar).is_none()
            || self.slot_placement(ThemeShellSlotId::Content).is_none()
        {
            return false;
        }
        for &slot in THEME_SHELL_SLOT_IDS {
            let has_any = self
                .areas
                .iter()
                .any(|row| row.contains(&ThemeShellGridArea::Slot(slot)));
            if has_any && self.slot_placement(slot).is_none() {
                return false;
            }
        }
        true
    }
}

/// Complete customizable shell layout supporting desktop and optional compact responsive fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeShellLayout {
    pub desktop: ThemeShellGrid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact: Option<ThemeShellGrid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation: Option<ThemeShellNavigationMode>,
}

/// Resolved shell layout ready for GPUI or CSS grid consumption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedThemeShellLayout {
    pub grid: ThemeShellGrid,
    pub show_navigation: bool,
    pub show_player_bar: bool,
    pub navigation_mode: ThemeShellNavigationMode,
    pub title_bar: ShellSlotPlacement,
    pub content: ShellSlotPlacement,
    pub navigation: Option<ShellSlotPlacement>,
    pub player_bar: Option<ShellSlotPlacement>,
}

impl ThemeShellLayout {
    /// Resolves either the desktop or compact layout (`compact` falls back to `desktop`).
    pub fn resolve_for_breakpoint(&self, is_compact: bool) -> Option<ResolvedThemeShellLayout> {
        let grid = if is_compact {
            self.compact.as_ref().unwrap_or(&self.desktop)
        } else {
            &self.desktop
        };
        if !grid.is_valid() {
            return None;
        }
        let navigation_mode = self.navigation.unwrap_or_default();
        let navigation_placement = grid.slot_placement(ThemeShellSlotId::Navigation);
        let player_bar_placement = grid.slot_placement(ThemeShellSlotId::PlayerBar);
        Some(ResolvedThemeShellLayout {
            grid: grid.clone(),
            show_navigation: navigation_mode != ThemeShellNavigationMode::Hidden
                && navigation_placement.is_some(),
            show_player_bar: player_bar_placement.is_some(),
            navigation_mode,
            title_bar: grid.slot_placement(ThemeShellSlotId::TitleBar)?,
            content: grid.slot_placement(ThemeShellSlotId::Content)?,
            navigation: navigation_placement,
            player_bar: player_bar_placement,
        })
    }
}

/// Collects sorted diagnostic paths for any invalid fields in a JSON `ThemeShellLayout`
/// (`findInvalidThemeShellLayoutFields` in `src/shared/themeLayout.ts`).
pub fn find_invalid_theme_shell_layout_fields(value: &serde_json::Value) -> Vec<String> {
    let Some(obj) = value.as_object() else {
        return vec!["layout".to_string()];
    };
    let mut invalid = BTreeSet::new();
    for key in obj.keys() {
        if !matches!(key.as_str(), "desktop" | "compact" | "navigation") {
            invalid.insert(format!("layout.{key}"));
        }
    }
    collect_grid_issues(
        obj.get("desktop").unwrap_or(&serde_json::Value::Null),
        "layout.desktop",
        &mut invalid,
    );
    if let Some(compact) = obj.get("compact") {
        if !compact.is_null() {
            collect_grid_issues(compact, "layout.compact", &mut invalid);
        }
    }
    if let Some(nav) = obj.get("navigation") {
        if !nav.is_null()
            && nav
                .as_str()
                .and_then(ThemeShellNavigationMode::from_str_id)
                .is_none()
        {
            invalid.insert("layout.navigation".to_string());
        }
    }
    invalid.into_iter().collect()
}

fn collect_grid_issues(value: &serde_json::Value, path: &str, invalid: &mut BTreeSet<String>) {
    let Some(obj) = value.as_object() else {
        invalid.insert(path.to_string());
        return;
    };
    for key in obj.keys() {
        if !matches!(key.as_str(), "columns" | "rows" | "areas") {
            invalid.insert(format!("{path}.{key}"));
        }
    }
    let columns = obj.get("columns");
    let rows = obj.get("rows");
    let areas = obj.get("areas");

    if !is_track_list(columns) {
        invalid.insert(format!("{path}.columns"));
    }
    if !is_track_list(rows) {
        invalid.insert(format!("{path}.rows"));
    }
    let Some(area_rows) = areas.and_then(|v| v.as_array()) else {
        invalid.insert(format!("{path}.areas"));
        return;
    };
    let expected_cols = columns.and_then(|v| v.as_array()).map(|a| a.len());
    if let Some(row_arr) = rows.and_then(|v| v.as_array()) {
        if area_rows.len() != row_arr.len() {
            invalid.insert(format!("{path}.areas"));
        }
    }

    let mut cells: Vec<Vec<ThemeShellGridArea>> = Vec::new();
    for (row_idx, row_val) in area_rows.iter().enumerate() {
        let Some(row_cells) = row_val.as_array() else {
            invalid.insert(format!("{path}.areas"));
            continue;
        };
        if expected_cols.is_some_and(|cols| row_cells.len() != cols) {
            invalid.insert(format!("{path}.areas"));
            continue;
        }
        let mut normalized_row = Vec::with_capacity(row_cells.len());
        for (col_idx, cell_val) in row_cells.iter().enumerate() {
            match cell_val.as_str() {
                Some(".") => normalized_row.push(ThemeShellGridArea::Empty),
                Some(s) => match ThemeShellSlotId::from_str_id(s) {
                    Some(slot) => normalized_row.push(ThemeShellGridArea::Slot(slot)),
                    None => {
                        invalid.insert(format!("{path}.areas[{row_idx}][{col_idx}]"));
                    }
                },
                None => {
                    invalid.insert(format!("{path}.areas[{row_idx}][{col_idx}]"));
                }
            }
        }
        cells.push(normalized_row);
    }

    let mut has_required_slots = true;
    for required in [ThemeShellSlotId::TitleBar, ThemeShellSlotId::Content] {
        let present = cells
            .iter()
            .any(|row| row.contains(&ThemeShellGridArea::Slot(required)));
        if !present {
            invalid.insert(format!("{path}.areas.{}", required.as_str()));
            has_required_slots = false;
        }
    }
    if has_required_slots && !cells.is_empty() {
        collect_non_rectangular_areas(&cells, path, invalid);
    }
}

fn is_track_list(value: Option<&serde_json::Value>) -> bool {
    let Some(arr) = value.and_then(|v| v.as_array()) else {
        return false;
    };
    !arr.is_empty()
        && arr.len() <= MAX_GRID_TRACKS
        && arr.iter().all(|v| {
            v.as_str()
                .and_then(ThemeShellTrackId::from_str_id)
                .is_some()
        })
}

fn collect_non_rectangular_areas(
    cells: &[Vec<ThemeShellGridArea>],
    path: &str,
    invalid: &mut BTreeSet<String>,
) {
    for &slot in THEME_SHELL_SLOT_IDS {
        let mut coords = Vec::new();
        for (r, row) in cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if *cell == ThemeShellGridArea::Slot(slot) {
                    coords.push((r, c));
                }
            }
        }
        if coords.is_empty() {
            continue;
        }
        let first_row = coords.iter().map(|&(r, _)| r).min().unwrap_or(0);
        let last_row = coords.iter().map(|&(r, _)| r).max().unwrap_or(0);
        let first_col = coords.iter().map(|&(_, c)| c).min().unwrap_or(0);
        let last_col = coords.iter().map(|&(_, c)| c).max().unwrap_or(0);
        'outer: for r in first_row..=last_row {
            for c in first_col..=last_col {
                if cells.get(r).and_then(|row| row.get(c)) != Some(&ThemeShellGridArea::Slot(slot))
                {
                    invalid.insert(format!("{path}.areas.{}", slot.as_str()));
                    break 'outer;
                }
            }
        }
    }
}

/// Validates and parses an untrusted JSON `ThemeShellLayout` (`normalizeThemeShellLayout`).
pub fn normalize_theme_shell_layout_json(value: &serde_json::Value) -> Option<ThemeShellLayout> {
    if !find_invalid_theme_shell_layout_fields(value).is_empty() {
        return None;
    }
    let obj = value.as_object()?;
    let desktop = parse_grid(obj.get("desktop")?)?;
    let compact = match obj.get("compact") {
        None | Some(serde_json::Value::Null) => None,
        Some(c) => Some(parse_grid(c)?),
    };
    let navigation = obj
        .get("navigation")
        .and_then(|v| v.as_str())
        .and_then(ThemeShellNavigationMode::from_str_id);
    Some(ThemeShellLayout {
        desktop,
        compact,
        navigation,
    })
}

fn parse_grid(value: &serde_json::Value) -> Option<ThemeShellGrid> {
    let obj = value.as_object()?;
    let columns: Vec<ThemeShellTrackId> = obj
        .get("columns")?
        .as_array()?
        .iter()
        .map(|v| v.as_str().and_then(ThemeShellTrackId::from_str_id))
        .collect::<Option<Vec<_>>>()?;
    let rows: Vec<ThemeShellTrackId> = obj
        .get("rows")?
        .as_array()?
        .iter()
        .map(|v| v.as_str().and_then(ThemeShellTrackId::from_str_id))
        .collect::<Option<Vec<_>>>()?;
    let mut areas = Vec::new();
    for row in obj.get("areas")?.as_array()? {
        let mut cells = Vec::new();
        for cell in row.as_array()? {
            match cell.as_str() {
                Some(".") => cells.push(ThemeShellGridArea::Empty),
                Some(s) => cells.push(ThemeShellGridArea::Slot(ThemeShellSlotId::from_str_id(s)?)),
                None => return None,
            }
        }
        areas.push(cells);
    }
    let grid = ThemeShellGrid {
        columns,
        rows,
        areas,
    };
    if grid.is_valid() { Some(grid) } else { None }
}

/// Emits CSS Grid custom properties (`--te-shell-*`) for desktop and compact breakpoints.
pub fn theme_shell_layout_to_css_variables(
    layout: Option<&ThemeShellLayout>,
) -> IndexMap<String, String> {
    let Some(layout) = layout else {
        return IndexMap::new();
    };
    let (d_cols, d_rows, d_areas) = grid_to_css_strings(&layout.desktop);
    let compact_grid = layout.compact.as_ref().unwrap_or(&layout.desktop);
    let (c_cols, c_rows, c_areas) = grid_to_css_strings(compact_grid);

    let mut vars = IndexMap::new();
    vars.insert("--te-shell-template-columns".into(), d_cols);
    vars.insert("--te-shell-template-rows".into(), d_rows);
    vars.insert("--te-shell-template-areas".into(), d_areas);
    vars.insert(
        "--te-shell-navigation-display".into(),
        slot_display(
            &layout.desktop,
            ThemeShellSlotId::Navigation,
            layout.navigation,
        )
        .into(),
    );
    vars.insert(
        "--te-shell-player-bar-display".into(),
        slot_display(
            &layout.desktop,
            ThemeShellSlotId::PlayerBar,
            layout.navigation,
        )
        .into(),
    );
    vars.insert("--te-shell-compact-template-columns".into(), c_cols);
    vars.insert("--te-shell-compact-template-rows".into(), c_rows);
    vars.insert("--te-shell-compact-template-areas".into(), c_areas);
    vars.insert(
        "--te-shell-compact-navigation-display".into(),
        slot_display(
            compact_grid,
            ThemeShellSlotId::Navigation,
            layout.navigation,
        )
        .into(),
    );
    vars.insert(
        "--te-shell-compact-player-bar-display".into(),
        slot_display(compact_grid, ThemeShellSlotId::PlayerBar, layout.navigation).into(),
    );
    vars
}

/// Emits HTML `data-te-shell-*` attributes when a custom shell layout is present.
pub fn theme_shell_layout_to_data_attributes(
    layout: Option<&ThemeShellLayout>,
) -> IndexMap<String, String> {
    let Some(layout) = layout else {
        return IndexMap::new();
    };
    let mut attrs = IndexMap::new();
    attrs.insert("data-te-shell-layout".into(), "custom".into());
    attrs.insert(
        "data-te-shell-navigation".into(),
        layout.navigation.unwrap_or_default().as_str().into(),
    );
    attrs
}

fn grid_to_css_strings(grid: &ThemeShellGrid) -> (String, String, String) {
    let columns = grid
        .columns
        .iter()
        .map(|t| t.css_track())
        .collect::<Vec<_>>()
        .join(" ");
    let rows = grid
        .rows
        .iter()
        .map(|t| t.css_track())
        .collect::<Vec<_>>()
        .join(" ");
    let areas = grid
        .areas
        .iter()
        .map(|row| {
            let cells = row.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(" ");
            format!("'{cells}'")
        })
        .collect::<Vec<_>>()
        .join(" ");
    (columns, rows, areas)
}

fn slot_display(
    grid: &ThemeShellGrid,
    slot: ThemeShellSlotId,
    navigation: Option<ThemeShellNavigationMode>,
) -> &'static str {
    if slot == ThemeShellSlotId::Navigation && navigation == Some(ThemeShellNavigationMode::Hidden)
    {
        return "none";
    }
    let present = grid
        .areas
        .iter()
        .any(|row| row.contains(&ThemeShellGridArea::Slot(slot)));
    if present { "block" } else { "none" }
}
