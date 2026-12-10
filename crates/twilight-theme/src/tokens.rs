//! Theme token definitions (`--te-*`), normalization, and CSS variable emission.

use crate::color::{ThemeTone, is_theme_color};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;

#[path = "tokens_data.rs"]
mod tokens_data;
pub use tokens_data::THEME_TOKEN_DEFINITIONS;

/// Default schema version for v1 theme documents.
pub const THEME_DOCUMENT_SCHEMA_VERSION: u32 = 1;
/// Default schema version for v2 theme profiles.
pub const THEME_PROFILE_SCHEMA_VERSION: u32 = 2;
/// Built-in default preset identifier.
pub const TWILIGHT_DEFAULT_THEME_ID: &str = "builtin:twilight-echo-default";

/// Token functional group in Theme Studio and token definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeTokenGroup {
    /// Color palette tokens (`color.*`, `surface.*`, etc.).
    Colors,
    /// Font families, sizes, weights, and chrome text tokens.
    Typography,
    /// Material alpha, blur, border, and glow tokens.
    Materials,
    /// Radii and shape tokens.
    Shape,
    /// Shell / menu geometry tokens.
    Layout,
    /// Timing and easing curve tokens.
    Motion,
    /// Now-playing & player-bar tokens (`playback.*`).
    Playback,
}

/// Value domain of a theme token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeTokenKind {
    /// CSS color literal (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `transparent`, `currentColor`).
    Color,
    /// CSS dimension length with unit (e.g. `12px`, `0.2s`).
    Length,
    /// Numeric value, optionally carrying a unit suffix (`%`, `deg`, etc.).
    Number,
    /// Font-family stack.
    Font,
    /// CSS box-shadow / text-shadow expression.
    Shadow,
    /// CSS filter / backdrop-filter expression.
    Filter,
    /// CSS gradient expression.
    Gradient,
    /// CSS timing function (`cubic-bezier(...)`).
    Easing,
    /// Enumerated fixed string options.
    Enum,
    /// Raw CSS value fragment (e.g. `37, 99, 235` for `--te-primary-rgb`).
    Raw,
}

/// Dynamic adaptation mode declared on a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeTokenAdaptive {
    /// Token participates in album-cover accent adaptation (`createThemeAccentTokenOverrides`).
    #[serde(rename = "cover-accent")]
    CoverAccent,
}

/// Metadata and light/dark defaults for a single `--te-*` theme token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokenDefinition {
    /// Canonical dot-separated token identifier (for example `color.primary.500`).
    pub id: &'static str,
    /// Corresponding CSS custom property name (`--te-*`).
    pub css_variable: &'static str,
    /// Human-readable Chinese/UI display label.
    pub label: &'static str,
    /// Logical token category.
    pub group: ThemeTokenGroup,
    /// Owning UI surface identifier (`global`, `sidebar`, `playbar`, etc.).
    pub surface: &'static str,
    /// Validation kind for user & plugin overrides.
    pub kind: ThemeTokenKind,
    /// Default CSS value in `pureWhite` tone.
    pub default_pure_white: &'static str,
    /// Default CSS value in `dark` tone.
    pub default_dark: &'static str,
    /// Optional numeric lower bound.
    pub min: Option<f64>,
    /// Optional numeric upper bound.
    pub max: Option<f64>,
    /// Optional editor slider step increment.
    pub step: Option<f64>,
    /// Optional unit suffix (`px`, `%`, `deg`, `s`).
    pub unit: Option<&'static str>,
    /// Allowed options when `kind == ThemeTokenKind::Enum`.
    pub options: Option<&'static [&'static str]>,
    /// Adaptive solver participation (`cover-accent`).
    pub adaptive: Option<ThemeTokenAdaptive>,
}

impl ThemeTokenDefinition {
    /// Returns the default token value for `tone`.
    pub const fn default_for(&self, tone: ThemeTone) -> &'static str {
        match tone {
            ThemeTone::PureWhite => self.default_pure_white,
            ThemeTone::Dark => self.default_dark,
        }
    }
}

static TOKEN_BY_ID: LazyLock<HashMap<&'static str, &'static ThemeTokenDefinition>> =
    LazyLock::new(|| {
        THEME_TOKEN_DEFINITIONS
            .iter()
            .map(|def| (def.id, def))
            .collect()
    });

static TOKEN_BY_CSS_VAR: LazyLock<HashMap<&'static str, &'static ThemeTokenDefinition>> =
    LazyLock::new(|| {
        THEME_TOKEN_DEFINITIONS
            .iter()
            .map(|def| (def.css_variable, def))
            .collect()
    });

/// Looks up a token definition by canonical ID (e.g. `color.primary.500`).
pub fn get_theme_token_definition(id: &str) -> Option<&'static ThemeTokenDefinition> {
    TOKEN_BY_ID.get(id).copied()
}

/// Looks up a token definition by CSS custom property name (e.g. `--te-primary-500`).
pub fn find_theme_token_by_css_var(css_var: &str) -> Option<&'static ThemeTokenDefinition> {
    TOKEN_BY_CSS_VAR.get(css_var).copied()
}

/// Builds the full 168-entry default token map (`TWILIGHT_DEFAULT_THEME.variants[tone].tokens`).
pub fn twilight_default_tokens(tone: ThemeTone) -> IndexMap<String, String> {
    THEME_TOKEN_DEFINITIONS
        .iter()
        .map(|def| (def.id.to_string(), def.default_for(tone).to_string()))
        .collect()
}

/// Checks whether `value` contains injection-unsafe CSS constructs (`;`, `{`, `}`, `url(...)`, `@import`, `expression(...)`).
pub(crate) fn has_unsafe_css_value_constructs(value: &str) -> bool {
    if value.contains([';', '{', '}']) {
        return true;
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("@import") {
        return true;
    }
    contains_fn_call(&lower, "url") || contains_fn_call(&lower, "expression")
}

fn contains_fn_call(lower: &str, name: &str) -> bool {
    let mut rest = lower;
    while let Some(pos) = rest.find(name) {
        let before_ok = pos == 0
            || !rest[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let after = &rest[pos + name.len()..];
        let trimmed = after.trim_start();
        if before_ok && trimmed.starts_with('(') {
            return true;
        }
        rest = &rest[pos + name.len()..];
    }
    false
}

/// Validates and trims a single theme token override against `THEME_TOKEN_DEFINITIONS`.
///
/// Returns `None` if `id` is unknown, `value` is empty/oversized (`> 240`), contains unsafe CSS,
/// or fails kind/unit/bound validation.
pub fn normalize_theme_token_value(id: &str, value: &str) -> Option<String> {
    let definition = get_theme_token_definition(id)?;
    let normalized = value.trim();
    if normalized.is_empty() || normalized.chars().count() > 240 {
        return None;
    }
    if has_unsafe_css_value_constructs(normalized) {
        return None;
    }
    match definition.kind {
        ThemeTokenKind::Color => {
            if !is_theme_color(normalized) {
                return None;
            }
        }
        ThemeTokenKind::Enum => {
            let options = definition.options?;
            if !options.contains(&normalized) {
                return None;
            }
        }
        ThemeTokenKind::Number => {
            let number_text = match definition.unit {
                Some(unit) => normalized.strip_suffix(unit)?,
                None => normalized,
            };
            if number_text.trim().is_empty() {
                return None;
            }
            let number: f64 = number_text.parse().ok()?;
            if !number.is_finite() {
                return None;
            }
            if let Some(min) = definition.min {
                if number < min {
                    return None;
                }
            }
            if let Some(max) = definition.max {
                if number > max {
                    return None;
                }
            }
        }
        ThemeTokenKind::Length => {
            if let Some(unit) = definition.unit {
                let number_text = normalized.strip_suffix(unit)?;
                if !is_simple_decimal(number_text) {
                    return None;
                }
                let number: f64 = number_text.parse().ok()?;
                if !number.is_finite() {
                    return None;
                }
                if let Some(min) = definition.min {
                    if number < min {
                        return None;
                    }
                }
                if let Some(max) = definition.max {
                    if number > max {
                        return None;
                    }
                }
            }
        }
        ThemeTokenKind::Font
        | ThemeTokenKind::Shadow
        | ThemeTokenKind::Filter
        | ThemeTokenKind::Gradient
        | ThemeTokenKind::Easing
        | ThemeTokenKind::Raw => {}
    }
    Some(normalized.to_string())
}

fn is_simple_decimal(s: &str) -> bool {
    let rest = s.strip_prefix('-').unwrap_or(s);
    if rest.is_empty() {
        return false;
    }
    match rest.split_once('.') {
        Some((int_part, frac_part)) => {
            !int_part.is_empty()
                && !frac_part.is_empty()
                && int_part.bytes().all(|b| b.is_ascii_digit())
                && frac_part.bytes().all(|b| b.is_ascii_digit())
        }
        None => rest.bytes().all(|b| b.is_ascii_digit()),
    }
}

/// Validates and retains only recognized, valid token overrides from a raw string map.
pub fn normalize_theme_token_overrides(raw: &IndexMap<String, String>) -> IndexMap<String, String> {
    let mut result = IndexMap::new();
    for (id, value) in raw {
        if let Some(normalized) = normalize_theme_token_value(id, value) {
            result.insert(id.clone(), normalized);
        }
    }
    result
}

/// Normalizes token overrides directly from a JSON object (`serde_json::Map`).
pub fn normalize_theme_token_overrides_json(
    raw: &serde_json::Map<String, serde_json::Value>,
) -> IndexMap<String, String> {
    let mut result = IndexMap::new();
    for (id, value) in raw {
        if let Some(s) = value.as_str() {
            if let Some(normalized) = normalize_theme_token_value(id, s) {
                result.insert(id.clone(), normalized);
            }
        }
    }
    result
}

/// Converts a token map into `--te-*` (and derived `--te-accent`, `--brand-50..700`, `--te-accent-soft`)
/// CSS custom properties, matching `themeTokensToCssVariables` in `src/shared/theme.ts`.
pub fn theme_tokens_to_css_variables(
    tokens: &IndexMap<String, String>,
) -> IndexMap<String, String> {
    let mut variables = IndexMap::new();
    for (id, value) in tokens {
        if let Some(definition) = get_theme_token_definition(id) {
            variables.insert(definition.css_variable.to_string(), value.clone());
        }
    }
    if let Some(primary500) = variables.get("--te-primary-500").cloned() {
        let primary400 = variables
            .get("--te-primary-400")
            .cloned()
            .unwrap_or_else(|| primary500.clone());
        let primary300 = variables
            .get("--te-primary-300")
            .cloned()
            .unwrap_or_else(|| primary500.clone());
        variables.insert("--te-accent".into(), primary500.clone());
        variables.insert("--brand-50".into(), primary300.clone());
        variables.insert("--brand-100".into(), primary300.clone());
        variables.insert("--brand-200".into(), primary300.clone());
        variables.insert("--brand-300".into(), primary300);
        variables.insert("--brand-400".into(), primary400);
        variables.insert("--brand-500".into(), primary500.clone());
        variables.insert("--brand-600".into(), primary500.clone());
        variables.insert("--brand-700".into(), primary500);
    }
    if let Some(active) = variables.get("--te-active-bg").cloned() {
        variables.insert("--te-accent-soft".into(), active);
    }
    variables
}
