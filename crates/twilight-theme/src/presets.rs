//! Built-in theme presets (8 presets), user theme profiles/library,
//! playerBar preset mode resolver (`themePlayerBar.ts`), and structured plugin themes (v1/v2/v3).

use crate::appearance::{
    AppearanceDraft, AppearanceLayersSettings, normalize_appearance_layers_json,
};
use crate::assets::{
    ThemeAssetType, encode_uri_component, is_theme_image_source, is_valid_asset_id,
    is_valid_theme_id, lowercase_extension,
};
use crate::color::ThemeTone;
use crate::layout::{
    THEME_SHELL_MANAGED_DATA_ATTRIBUTES, ThemeShellLayout, normalize_theme_shell_layout_json,
};
use crate::modes::{
    THEME_MODE_DEFINITIONS, THEME_VISIBILITY_SLOT_IDS, ThemeIconSlot, ThemeModes,
    ThemeToneSchedule, ThemeVisibilitySlotId, normalize_theme_modes_json,
    normalize_theme_tone_schedule, resolve_theme_modes,
};
use crate::tokens::{
    THEME_PROFILE_SCHEMA_VERSION, THEME_TOKEN_DEFINITIONS, TWILIGHT_DEFAULT_THEME_ID,
    has_unsafe_css_value_constructs, normalize_theme_token_overrides,
    normalize_theme_token_overrides_json, theme_tokens_to_css_variables, twilight_default_tokens,
};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::LazyLock;

#[path = "presets_data.rs"]
mod presets_data;
pub use presets_data::BUILT_IN_PRESET_SPECS;

pub const STRUCTURED_PLUGIN_THEME_MODE_SCHEMA_VERSION: u32 = 2;
pub const STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION: u32 = 3;
pub const THEME_ARCHIVE_SCHEMA_VERSION: u32 = 2;
pub const THEME_LIBRARY_SCHEMA_VERSION: u32 = 1;
pub const MAX_USER_THEME_PROFILES: usize = 32;
pub const MAX_THEME_PROFILE_HISTORY_ENTRIES: usize = 8;
pub const MAX_THEME_PROFILE_HISTORY_BYTES: usize = 256 * 1024;

/// Built-in preset enum covering all 8 factory presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltInThemePresetId {
    #[serde(rename = "builtin:twilight-echo-default")]
    TwilightEchoDefault,
    #[serde(rename = "builtin:aurora-reference")]
    AuroraReference,
    #[serde(rename = "builtin:obsidian-glass")]
    ObsidianGlass,
    #[serde(rename = "builtin:paper-light")]
    PaperLight,
    #[serde(rename = "builtin:neon-gradient")]
    NeonGradient,
    #[serde(rename = "builtin:studio-split")]
    StudioSplit,
    #[serde(rename = "builtin:zen-minimal")]
    ZenMinimal,
    #[serde(rename = "builtin:flat-poster")]
    FlatPoster,
}

impl BuiltInThemePresetId {
    /// Returns the `builtin:*` identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TwilightEchoDefault => "builtin:twilight-echo-default",
            Self::AuroraReference => "builtin:aurora-reference",
            Self::ObsidianGlass => "builtin:obsidian-glass",
            Self::PaperLight => "builtin:paper-light",
            Self::NeonGradient => "builtin:neon-gradient",
            Self::StudioSplit => "builtin:studio-split",
            Self::ZenMinimal => "builtin:zen-minimal",
            Self::FlatPoster => "builtin:flat-poster",
        }
    }

    /// Parses a `builtin:*` string.
    pub fn from_str_id(id: &str) -> Option<Self> {
        BUILT_IN_THEME_PRESET_IDS
            .iter()
            .copied()
            .find(|preset| preset.as_str() == id)
    }

    /// Layout key stripped of the `builtin:` prefix (`"twilight-echo-default"`, etc.).
    pub fn layout_key(self) -> &'static str {
        self.as_str()
            .strip_prefix("builtin:")
            .unwrap_or(self.as_str())
    }
}

/// Ordered array of all 8 built-in preset identifiers.
pub const BUILT_IN_THEME_PRESET_IDS: &[BuiltInThemePresetId] = &[
    BuiltInThemePresetId::TwilightEchoDefault,
    BuiltInThemePresetId::AuroraReference,
    BuiltInThemePresetId::ObsidianGlass,
    BuiltInThemePresetId::PaperLight,
    BuiltInThemePresetId::NeonGradient,
    BuiltInThemePresetId::StudioSplit,
    BuiltInThemePresetId::ZenMinimal,
    BuiltInThemePresetId::FlatPoster,
];

/// Returns true if `value` matches one of the 8 built-in preset IDs.
pub fn is_built_in_theme_preset_id(value: &str) -> bool {
    BuiltInThemePresetId::from_str_id(value).is_some()
}

/// Static mini-player defaults entry in `presets_data.rs`.
pub struct StaticMiniPlayerDefaults {
    pub surface_color: Option<&'static str>,
    pub accent_color: Option<&'static str>,
    pub primary_text_color: Option<&'static str>,
    pub muted_text_color: Option<&'static str>,
    pub font_family: Option<&'static str>,
    pub surface_opacity: Option<f64>,
    pub glass_blur: Option<f64>,
    pub corner_radius: Option<f64>,
    pub border_width: Option<f64>,
    pub border_color: Option<&'static str>,
    pub shadow_strength: Option<f64>,
    pub shadow_color: Option<&'static str>,
}

/// Static desktop-lyrics defaults entry in `presets_data.rs`.
pub struct StaticDesktopLyricsDefaults {
    pub font_family: Option<&'static str>,
    pub font_size: Option<f64>,
    pub font_weight: Option<f64>,
    pub color: Option<&'static str>,
    pub highlight_color: Option<&'static str>,
    pub background_color: Option<&'static str>,
    pub background_opacity: Option<f64>,
    pub shadow: Option<bool>,
    pub shadow_blur: Option<f64>,
    pub shadow_color: Option<&'static str>,
}

/// Static companion-window defaults entry in `presets_data.rs`.
pub struct StaticWindowDefaults {
    pub mini_player: Option<StaticMiniPlayerDefaults>,
    pub desktop_lyrics: Option<StaticDesktopLyricsDefaults>,
}

/// Static specification of a single built-in theme preset.
pub struct StaticPresetSpec {
    pub preset_id: BuiltInThemePresetId,
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub pure_white_overrides: &'static [(&'static str, &'static str)],
    pub dark_overrides: &'static [(&'static str, &'static str)],
    pub mode_overrides: &'static [(&'static str, &'static str)],
    pub include_all_visibility_slots: bool,
    pub visibility_false: &'static [ThemeVisibilitySlotId],
    pub window_defaults: StaticWindowDefaults,
}

impl StaticPresetSpec {
    /// Materializes this static preset spec into an owned `ThemeProfileV2`.
    pub fn to_profile(&self) -> ThemeProfileV2 {
        let mut pw = IndexMap::new();
        for &(k, v) in self.pure_white_overrides {
            pw.insert(k.to_string(), v.to_string());
        }
        let mut dk = IndexMap::new();
        for &(k, v) in self.dark_overrides {
            dk.insert(k.to_string(), v.to_string());
        }

        let mut mode_root = serde_json::Map::new();
        for &(dotted_id, opt_val) in self.mode_overrides {
            if let Some((domain, key)) = dotted_id.split_once('.') {
                let sec = mode_root
                    .entry(domain.to_string())
                    .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                if let Some(sec_map) = sec.as_object_mut() {
                    sec_map.insert(
                        key.to_string(),
                        serde_json::Value::String(opt_val.to_string()),
                    );
                }
            }
        }
        if self.include_all_visibility_slots {
            let mut vis = serde_json::Map::new();
            for &slot in THEME_VISIBILITY_SLOT_IDS {
                let enabled = !self.visibility_false.contains(&slot);
                vis.insert(slot.as_str().to_string(), serde_json::Value::Bool(enabled));
            }
            mode_root.insert("visibility".to_string(), serde_json::Value::Object(vis));
        }
        let modes = normalize_theme_modes_json(&serde_json::Value::Object(mode_root));

        let mini_player =
            self.window_defaults
                .mini_player
                .as_ref()
                .map(|mp| ThemeMiniPlayerDefaults {
                    surface_color: mp.surface_color.map(str::to_string),
                    accent_color: mp.accent_color.map(str::to_string),
                    primary_text_color: mp.primary_text_color.map(str::to_string),
                    muted_text_color: mp.muted_text_color.map(str::to_string),
                    font_family: mp.font_family.map(str::to_string),
                    surface_opacity: mp.surface_opacity,
                    glass_blur: mp.glass_blur,
                    corner_radius: mp.corner_radius,
                    border_width: mp.border_width,
                    border_color: mp.border_color.map(str::to_string),
                    shadow_strength: mp.shadow_strength,
                    shadow_color: mp.shadow_color.map(str::to_string),
                });
        let desktop_lyrics =
            self.window_defaults
                .desktop_lyrics
                .as_ref()
                .map(|dl| ThemeDesktopLyricsDefaults {
                    font_family: dl.font_family.map(str::to_string),
                    font_size: dl.font_size,
                    font_weight: dl.font_weight,
                    color: dl.color.map(str::to_string),
                    highlight_color: dl.highlight_color.map(str::to_string),
                    background_color: dl.background_color.map(str::to_string),
                    background_opacity: dl.background_opacity,
                    shadow: dl.shadow,
                    shadow_blur: dl.shadow_blur,
                    shadow_color: dl.shadow_color.map(str::to_string),
                });
        let window_defaults = if mini_player.is_some() || desktop_lyrics.is_some() {
            Some(ThemeWindowDefaults {
                mini_player,
                desktop_lyrics,
            })
        } else {
            None
        };

        ThemeProfileV2 {
            schema_version: THEME_PROFILE_SCHEMA_VERSION,
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
            base_theme_id: TWILIGHT_DEFAULT_THEME_ID.to_string(),
            created_at: "1970-01-01T00:00:00.000Z".to_string(),
            updated_at: "1970-01-01T00:00:00.000Z".to_string(),
            overrides: ThemeProfileOverrides {
                pure_white: pw,
                dark: dk,
            },
            modes,
            tone_schedule: None,
            source: None,
            appearance_layers: None,
            window_defaults,
            assets: None,
            asset_bindings: None,
            icon_bindings: None,
        }
    }
}

/// Materialized list of all 8 built-in `ThemeProfileV2` presets (`BUILT_IN_THEME_PRESETS`).
pub static BUILT_IN_THEME_PRESETS: LazyLock<Vec<ThemeProfileV2>> = LazyLock::new(|| {
    BUILT_IN_PRESET_SPECS
        .iter()
        .map(StaticPresetSpec::to_profile)
        .collect()
});

/// Returns the built-in preset matching `id`, if any (`getBuiltInThemePreset`).
pub fn get_built_in_theme_preset(id: &str) -> Option<&'static ThemeProfileV2> {
    BUILT_IN_THEME_PRESETS.iter().find(|p| p.id == id)
}

/// Mini-player defaults declared on a preset, profile, or plugin theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeMiniPlayerDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_text_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted_text_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glass_blur: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_strength: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_color: Option<String>,
}

/// Desktop lyrics defaults declared on a preset, profile, or plugin theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDesktopLyricsDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_blur: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_color: Option<String>,
}

/// Combined secondary-window defaults (`miniPlayer` + `desktopLyrics`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeWindowDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mini_player: Option<ThemeMiniPlayerDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_lyrics: Option<ThemeDesktopLyricsDefaults>,
}

/// Binary file reference packaged inside a theme profile or archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeAssetReference {
    pub id: String,
    pub path: String,
    pub r#type: ThemeAssetType,
}

/// Asset ID bindings to theme background & font slots (`ThemeAssetBindings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeAssetBindings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streaming_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sans_font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounded_font: Option<String>,
}

/// Light & dark token override maps (`overrides: { pureWhite, dark }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileOverrides {
    pub pure_white: IndexMap<String, String>,
    pub dark: IndexMap<String, String>,
}

impl ThemeProfileOverrides {
    /// Returns immutable token overrides map for `tone`.
    pub fn for_tone(&self, tone: ThemeTone) -> &IndexMap<String, String> {
        match tone {
            ThemeTone::PureWhite => &self.pure_white,
            ThemeTone::Dark => &self.dark,
        }
    }

    /// Returns mutable token overrides map for `tone`.
    pub fn for_tone_mut(&mut self, tone: ThemeTone) -> &mut IndexMap<String, String> {
        match tone {
            ThemeTone::PureWhite => &mut self.pure_white,
            ThemeTone::Dark => &mut self.dark,
        }
    }
}

/// Source tracking when a user profile is derived from a built-in preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileSource {
    pub kind: String,
    pub preset_id: BuiltInThemePresetId,
}

/// Complete schema v2 theme profile (`ThemeProfileV2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileV2 {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub description: String,
    pub base_theme_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub overrides: ThemeProfileOverrides,
    pub modes: ThemeModes,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone_schedule: Option<ThemeToneSchedule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<ThemeProfileSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance_layers: Option<AppearanceLayersSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_defaults: Option<ThemeWindowDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<ThemeAssetReference>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_bindings: Option<ThemeAssetBindings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_bindings: Option<IndexMap<ThemeIconSlot, String>>,
}

/// Schema v1 theme archive profile representation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileV1 {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub description: String,
    pub base_theme_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub overrides: ThemeProfileOverrides,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_defaults: Option<ThemeWindowDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<ThemeAssetReference>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_bindings: Option<ThemeAssetBindings>,
}

/// Discriminated union selecting active theme (`builtin`, `user`, or `plugin`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ThemeSelection {
    Builtin {
        id: BuiltInThemePresetId,
    },
    User {
        id: String,
    },
    Plugin {
        #[serde(rename = "pluginId")]
        plugin_id: String,
        #[serde(rename = "themeId")]
        theme_id: String,
    },
}

impl Default for ThemeSelection {
    fn default() -> Self {
        Self::Builtin {
            id: BuiltInThemePresetId::TwilightEchoDefault,
        }
    }
}

/// Companion-window theme inheritance switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeWindowInheritance {
    pub mini_player: bool,
    pub desktop_lyrics: bool,
}

impl Default for ThemeWindowInheritance {
    fn default() -> Self {
        Self {
            mini_player: true,
            desktop_lyrics: true,
        }
    }
}

/// Saved snapshot entry inside `ThemeLibraryDocument::profile_history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeProfileHistoryEntry {
    pub saved_at: String,
    pub profile: ThemeProfileV2,
}

/// Persistent user theme library state (`ThemeLibraryDocument`, `schemaVersion: 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeLibraryDocument {
    pub schema_version: u32,
    pub active_theme: ThemeSelection,
    pub profiles: Vec<ThemeProfileV2>,
    pub window_inheritance: ThemeWindowInheritance,
    pub profile_history: IndexMap<String, Vec<ThemeProfileHistoryEntry>>,
}

impl Default for ThemeLibraryDocument {
    fn default() -> Self {
        Self {
            schema_version: THEME_LIBRARY_SCHEMA_VERSION,
            active_theme: ThemeSelection::default(),
            profiles: Vec::new(),
            window_inheritance: ThemeWindowInheritance::default(),
            profile_history: IndexMap::new(),
        }
    }
}

/// Variant token container inside `StructuredPluginTheme`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPluginVariant {
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub tokens: IndexMap<String, String>,
}

/// Light & dark variants map in `StructuredPluginTheme`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPluginVariants {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pure_white: Option<StructuredPluginVariant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<StructuredPluginVariant>,
}

impl StructuredPluginVariants {
    pub fn is_empty(&self) -> bool {
        self.pure_white.as_ref().is_none_or(|v| v.tokens.is_empty())
            && self.dark.as_ref().is_none_or(|v| v.tokens.is_empty())
    }

    pub fn for_tone(&self, tone: ThemeTone) -> Option<&StructuredPluginVariant> {
        match tone {
            ThemeTone::PureWhite => self.pure_white.as_ref(),
            ThemeTone::Dark => self.dark.as_ref(),
        }
    }
}

/// Versioned structured plugin theme payload (schemaVersion `1`, `2`, or `3`).
#[derive(Debug, Clone, PartialEq)]
pub enum StructuredPluginTheme {
    V1 {
        variants: StructuredPluginVariants,
        window_defaults: Option<ThemeWindowDefaults>,
    },
    V2 {
        variants: StructuredPluginVariants,
        modes: Option<ThemeModes>,
        window_defaults: Option<ThemeWindowDefaults>,
    },
    V3 {
        variants: StructuredPluginVariants,
        modes: Option<ThemeModes>,
        window_defaults: Option<ThemeWindowDefaults>,
        layout: Option<ThemeShellLayout>,
        appearance_layers: Option<AppearanceLayersSettings>,
        appearance: Option<AppearanceDraft>,
        tone_schedule: Option<ThemeToneSchedule>,
        icon_assets: Option<IndexMap<ThemeIconSlot, String>>,
    },
}

impl StructuredPluginTheme {
    /// Returns the schema version integer (`1`, `2`, or `3`).
    pub const fn schema_version(&self) -> u32 {
        match self {
            Self::V1 { .. } => 1,
            Self::V2 { .. } => 2,
            Self::V3 { .. } => 3,
        }
    }

    pub fn variants(&self) -> &StructuredPluginVariants {
        match self {
            Self::V1 { variants, .. } | Self::V2 { variants, .. } | Self::V3 { variants, .. } => {
                variants
            }
        }
    }

    pub fn modes(&self) -> Option<&ThemeModes> {
        match self {
            Self::V1 { .. } => None,
            Self::V2 { modes, .. } | Self::V3 { modes, .. } => modes.as_ref(),
        }
    }

    pub fn layout(&self) -> Option<&ThemeShellLayout> {
        match self {
            Self::V3 { layout, .. } => layout.as_ref(),
            _ => None,
        }
    }

    pub fn window_defaults(&self) -> Option<&ThemeWindowDefaults> {
        match self {
            Self::V1 {
                window_defaults, ..
            }
            | Self::V2 {
                window_defaults, ..
            }
            | Self::V3 {
                window_defaults, ..
            } => window_defaults.as_ref(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StructuredPluginThemeWire {
    schema_version: u32,
    #[serde(default)]
    variants: StructuredPluginVariants,
    #[serde(skip_serializing_if = "Option::is_none")]
    modes: Option<ThemeModes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_defaults: Option<ThemeWindowDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<ThemeShellLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance_layers: Option<AppearanceLayersSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance: Option<AppearanceDraft>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone_schedule: Option<ThemeToneSchedule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_assets: Option<IndexMap<ThemeIconSlot, String>>,
}

impl Serialize for StructuredPluginTheme {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire = match self {
            Self::V1 {
                variants,
                window_defaults,
            } => StructuredPluginThemeWire {
                schema_version: 1,
                variants: variants.clone(),
                modes: None,
                window_defaults: window_defaults.clone(),
                layout: None,
                appearance_layers: None,
                appearance: None,
                tone_schedule: None,
                icon_assets: None,
            },
            Self::V2 {
                variants,
                modes,
                window_defaults,
            } => StructuredPluginThemeWire {
                schema_version: 2,
                variants: variants.clone(),
                modes: modes.clone(),
                window_defaults: window_defaults.clone(),
                layout: None,
                appearance_layers: None,
                appearance: None,
                tone_schedule: None,
                icon_assets: None,
            },
            Self::V3 {
                variants,
                modes,
                window_defaults,
                layout,
                appearance_layers,
                appearance,
                tone_schedule,
                icon_assets,
            } => StructuredPluginThemeWire {
                schema_version: 3,
                variants: variants.clone(),
                modes: modes.clone(),
                window_defaults: window_defaults.clone(),
                layout: layout.clone(),
                appearance_layers: appearance_layers.clone(),
                appearance: appearance.clone(),
                tone_schedule: *tone_schedule,
                icon_assets: icon_assets.clone(),
            },
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StructuredPluginTheme {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let val = serde_json::Value::deserialize(deserializer)?;
        normalize_structured_plugin_theme_json(&val)
            .ok_or_else(|| serde::de::Error::custom("invalid StructuredPluginTheme"))
    }
}

// ---------------------------------------------------------------------------
// Resolution & Normalization Helpers (`src/shared/theme.ts`, `themePlayerBar.ts`)
// ---------------------------------------------------------------------------

fn resolve_profile_base_preset(profile: &ThemeProfileV2) -> Option<&'static ThemeProfileV2> {
    if profile.base_theme_id == profile.id || profile.base_theme_id == TWILIGHT_DEFAULT_THEME_ID {
        return None;
    }
    get_built_in_theme_preset(&profile.base_theme_id)
}

/// Resolves the complete 168-token map for `profile` at `tone` (`resolveThemeProfileTokens`).
pub fn resolve_theme_profile_tokens(
    profile: Option<&ThemeProfileV2>,
    tone: ThemeTone,
) -> IndexMap<String, String> {
    let Some(profile) = profile else {
        return IndexMap::new();
    };
    let mut merged = twilight_default_tokens(tone);
    if let Some(base_preset) = resolve_profile_base_preset(profile) {
        for (k, v) in base_preset.overrides.for_tone(tone) {
            merged.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in profile.overrides.for_tone(tone) {
        merged.insert(k.clone(), v.clone());
    }
    merged
}

/// Resolves complete `ThemeModes` for `profile` (`resolveThemeProfileModes`).
pub fn resolve_theme_profile_modes(profile: Option<&ThemeProfileV2>) -> ThemeModes {
    let base_modes = profile
        .and_then(resolve_profile_base_preset)
        .map(|p| &p.modes);
    resolve_theme_modes(profile.map(|p| &p.modes), base_modes)
}

/// Resolves merged companion-window defaults (`resolveThemeProfileWindowDefaults`).
pub fn resolve_theme_profile_window_defaults(
    profile: Option<&ThemeProfileV2>,
) -> ThemeWindowDefaults {
    let base = profile
        .and_then(resolve_profile_base_preset)
        .and_then(|p| p.window_defaults.as_ref());
    let curr = profile.and_then(|p| p.window_defaults.as_ref());

    let merge_mp = || -> Option<ThemeMiniPlayerDefaults> {
        let b = base.and_then(|w| w.mini_player.as_ref());
        let c = curr.and_then(|w| w.mini_player.as_ref());
        if b.is_none() && c.is_none() {
            return None;
        }
        Some(ThemeMiniPlayerDefaults {
            surface_color: c
                .and_then(|x| x.surface_color.clone())
                .or_else(|| b.and_then(|x| x.surface_color.clone())),
            accent_color: c
                .and_then(|x| x.accent_color.clone())
                .or_else(|| b.and_then(|x| x.accent_color.clone())),
            primary_text_color: c
                .and_then(|x| x.primary_text_color.clone())
                .or_else(|| b.and_then(|x| x.primary_text_color.clone())),
            muted_text_color: c
                .and_then(|x| x.muted_text_color.clone())
                .or_else(|| b.and_then(|x| x.muted_text_color.clone())),
            font_family: c
                .and_then(|x| x.font_family.clone())
                .or_else(|| b.and_then(|x| x.font_family.clone())),
            surface_opacity: c
                .and_then(|x| x.surface_opacity)
                .or_else(|| b.and_then(|x| x.surface_opacity)),
            glass_blur: c
                .and_then(|x| x.glass_blur)
                .or_else(|| b.and_then(|x| x.glass_blur)),
            corner_radius: c
                .and_then(|x| x.corner_radius)
                .or_else(|| b.and_then(|x| x.corner_radius)),
            border_width: c
                .and_then(|x| x.border_width)
                .or_else(|| b.and_then(|x| x.border_width)),
            border_color: c
                .and_then(|x| x.border_color.clone())
                .or_else(|| b.and_then(|x| x.border_color.clone())),
            shadow_strength: c
                .and_then(|x| x.shadow_strength)
                .or_else(|| b.and_then(|x| x.shadow_strength)),
            shadow_color: c
                .and_then(|x| x.shadow_color.clone())
                .or_else(|| b.and_then(|x| x.shadow_color.clone())),
        })
    };

    let merge_dl = || -> Option<ThemeDesktopLyricsDefaults> {
        let b = base.and_then(|w| w.desktop_lyrics.as_ref());
        let c = curr.and_then(|w| w.desktop_lyrics.as_ref());
        if b.is_none() && c.is_none() {
            return None;
        }
        Some(ThemeDesktopLyricsDefaults {
            font_family: c
                .and_then(|x| x.font_family.clone())
                .or_else(|| b.and_then(|x| x.font_family.clone())),
            font_size: c
                .and_then(|x| x.font_size)
                .or_else(|| b.and_then(|x| x.font_size)),
            font_weight: c
                .and_then(|x| x.font_weight)
                .or_else(|| b.and_then(|x| x.font_weight)),
            color: c
                .and_then(|x| x.color.clone())
                .or_else(|| b.and_then(|x| x.color.clone())),
            highlight_color: c
                .and_then(|x| x.highlight_color.clone())
                .or_else(|| b.and_then(|x| x.highlight_color.clone())),
            background_color: c
                .and_then(|x| x.background_color.clone())
                .or_else(|| b.and_then(|x| x.background_color.clone())),
            background_opacity: c
                .and_then(|x| x.background_opacity)
                .or_else(|| b.and_then(|x| x.background_opacity)),
            shadow: c
                .and_then(|x| x.shadow)
                .or_else(|| b.and_then(|x| x.shadow)),
            shadow_blur: c
                .and_then(|x| x.shadow_blur)
                .or_else(|| b.and_then(|x| x.shadow_blur)),
            shadow_color: c
                .and_then(|x| x.shadow_color.clone())
                .or_else(|| b.and_then(|x| x.shadow_color.clone())),
        })
    };

    ThemeWindowDefaults {
        mini_player: merge_mp(),
        desktop_lyrics: merge_dl(),
    }
}

/// Normalizes an untrusted JSON asset reference list (`normalizeThemeAssets`).
pub fn normalize_theme_assets_json(value: Option<&serde_json::Value>) -> Vec<ThemeAssetReference> {
    let Some(arr) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut assets = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut seen_paths = BTreeSet::new();
    for cand in arr.iter().take(64) {
        let Some(obj) = cand.as_object() else {
            continue;
        };
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let raw_path = obj
            .get("path")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().replace('\\', "/"))
            .unwrap_or_default();
        let asset_type = match obj.get("type").and_then(|v| v.as_str()) {
            Some("image") => ThemeAssetType::Image,
            Some("font") => ThemeAssetType::Font,
            _ => continue,
        };
        let ext = lowercase_extension(&raw_path);
        let valid_ext = match asset_type {
            ThemeAssetType::Font => ext == ".woff2",
            ThemeAssetType::Image => matches!(ext.as_str(), ".jpg" | ".jpeg" | ".png" | ".webp"),
        };
        let safe_path = !raw_path.is_empty()
            && raw_path.len() <= 240
            && !raw_path.starts_with('/')
            && !has_windows_drive_prefix(&raw_path)
            && raw_path
                .split('/')
                .all(|seg| !seg.is_empty() && seg != "..");
        if !is_valid_asset_id(id)
            || !safe_path
            || !valid_ext
            || seen_ids.contains(id)
            || seen_paths.contains(&raw_path)
        {
            continue;
        }
        seen_ids.insert(id.to_string());
        seen_paths.insert(raw_path.clone());
        assets.push(ThemeAssetReference {
            id: id.to_string(),
            path: raw_path,
            r#type: asset_type,
        });
    }
    assets
}

/// Validates and normalizes `ThemeProfileV1` / `ThemeProfileV2` JSON into `ThemeProfileV2`
/// (`normalizeThemeProfile` in `src/shared/theme.ts`).
pub fn normalize_theme_profile_json(value: &serde_json::Value) -> Option<ThemeProfileV2> {
    let obj = value.as_object()?;
    let schema_ver = obj.get("schemaVersion")?.as_u64()? as u32;
    if schema_ver != 1 && schema_ver != 2 {
        return None;
    }
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let name: String = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(80)
        .collect();
    if !is_valid_theme_id(id) || name.is_empty() || is_built_in_theme_preset_id(id) {
        return None;
    }
    let description: String = obj
        .get("description")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(240)
        .collect();
    let created_at = obj
        .get("createdAt")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("1970-01-01T00:00:00.000Z")
        .to_string();
    let updated_at = obj
        .get("updatedAt")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("1970-01-01T00:00:00.000Z")
        .to_string();

    let overrides_obj = obj.get("overrides").and_then(|v| v.as_object());
    let pw = overrides_obj
        .and_then(|o| o.get("pureWhite"))
        .and_then(|v| v.as_object())
        .map(normalize_theme_token_overrides_json)
        .unwrap_or_default();
    let dk = overrides_obj
        .and_then(|o| o.get("dark"))
        .and_then(|v| v.as_object())
        .map(normalize_theme_token_overrides_json)
        .unwrap_or_default();

    let assets = normalize_theme_assets_json(obj.get("assets"));
    let icon_bindings = normalize_icon_bindings_json(obj.get("iconBindings"), &assets);
    let asset_bindings = normalize_asset_bindings_json(obj.get("assetBindings"), &assets);

    let source = if schema_ver == 2 {
        obj.get("source")
            .and_then(|v| v.as_object())
            .and_then(|src| {
                if src.get("kind").and_then(|k| k.as_str()) == Some("builtin-preset") {
                    src.get("presetId")
                        .and_then(|p| p.as_str())
                        .and_then(BuiltInThemePresetId::from_str_id)
                        .map(|preset_id| ThemeProfileSource {
                            kind: "builtin-preset".into(),
                            preset_id,
                        })
                } else {
                    None
                }
            })
    } else {
        None
    };

    let tone_schedule = if schema_ver == 2 {
        obj.get("toneSchedule")
            .and_then(|v| serde_json::from_value::<ThemeToneSchedule>(v.clone()).ok())
            .and_then(normalize_theme_tone_schedule)
    } else {
        None
    };

    let base_theme_id = if let Some(src) = &source {
        src.preset_id.as_str().to_string()
    } else {
        obj.get("baseThemeId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect())
            .unwrap_or_else(|| TWILIGHT_DEFAULT_THEME_ID.to_string())
    };

    let modes = if schema_ver == 2 {
        obj.get("modes")
            .map(normalize_theme_modes_json)
            .unwrap_or_default()
    } else {
        ThemeModes::default()
    };

    let appearance_layers = obj
        .get("appearanceLayers")
        .filter(|v| !v.is_null())
        .map(normalize_appearance_layers_json);

    Some(ThemeProfileV2 {
        schema_version: THEME_PROFILE_SCHEMA_VERSION,
        id: id.to_string(),
        name,
        description,
        base_theme_id,
        created_at,
        updated_at,
        overrides: ThemeProfileOverrides {
            pure_white: pw,
            dark: dk,
        },
        modes,
        tone_schedule,
        source,
        appearance_layers,
        window_defaults: normalize_window_defaults_json(obj.get("windowDefaults")),
        assets: if assets.is_empty() {
            None
        } else {
            Some(assets)
        },
        asset_bindings,
        icon_bindings,
    })
}

/// Validates and normalizes `StructuredPluginTheme` JSON (`schemaVersion` 1, 2, or 3).
pub fn normalize_structured_plugin_theme_json(
    value: &serde_json::Value,
) -> Option<StructuredPluginTheme> {
    let obj = value.as_object()?;
    let schema_ver = obj.get("schemaVersion")?.as_u64()? as u32;
    if !matches!(schema_ver, 1..=3) {
        return None;
    }

    let variants_obj = obj.get("variants").and_then(|v| v.as_object());
    let parse_variant = |tone_key: &str| -> Option<StructuredPluginVariant> {
        let tokens_map = variants_obj
            .and_then(|v| v.get(tone_key))
            .and_then(|t| t.as_object())
            .and_then(|t| t.get("tokens"))
            .and_then(|t| t.as_object())
            .map(normalize_theme_token_overrides_json)
            .unwrap_or_default();
        if tokens_map.is_empty() {
            None
        } else {
            Some(StructuredPluginVariant { tokens: tokens_map })
        }
    };
    let variants = StructuredPluginVariants {
        pure_white: parse_variant("pureWhite"),
        dark: parse_variant("dark"),
    };
    let window_defaults = normalize_window_defaults_json(obj.get("windowDefaults"));
    let modes = if schema_ver >= 2 {
        obj.get("modes")
            .map(normalize_theme_modes_json)
            .filter(|m| !m.is_empty())
    } else {
        None
    };
    let has_declared_modes = schema_ver >= 2 && obj.get("modes").is_some_and(|m| m.is_object());

    let layout = if schema_ver == 3 {
        obj.get("layout")
            .and_then(normalize_theme_shell_layout_json)
    } else {
        None
    };
    let has_declared_layout = schema_ver == 3 && obj.get("layout").is_some_and(|l| !l.is_null());

    let appearance_layers = if schema_ver == 3 {
        obj.get("appearanceLayers")
            .filter(|v| v.is_object())
            .map(normalize_appearance_layers_json)
    } else {
        None
    };
    let appearance = if schema_ver == 3 {
        obj.get("appearance")
            .filter(|v| v.is_object())
            .and_then(|v| serde_json::from_value::<AppearanceDraft>(v.clone()).ok())
    } else {
        None
    };
    let tone_schedule = if schema_ver == 3 {
        obj.get("toneSchedule")
            .filter(|v| v.is_object())
            .and_then(|v| serde_json::from_value::<ThemeToneSchedule>(v.clone()).ok())
            .and_then(normalize_theme_tone_schedule)
    } else {
        None
    };
    let icon_assets = if schema_ver == 3 {
        obj.get("iconAssets")
            .and_then(|v| v.as_object())
            .and_then(|map| {
                let mut filtered = IndexMap::new();
                for (slot_key, url_val) in map {
                    if let (Some(slot), Some(url)) =
                        (ThemeIconSlot::from_str_id(slot_key), url_val.as_str())
                    {
                        if is_theme_image_source(url) {
                            filtered.insert(slot, url.to_string());
                        }
                    }
                }
                if filtered.is_empty() {
                    None
                } else {
                    Some(filtered)
                }
            })
    } else {
        None
    };

    if variants.is_empty()
        && window_defaults.is_none()
        && !has_declared_modes
        && (!has_declared_layout || layout.is_none())
        && appearance_layers.is_none()
        && appearance.is_none()
        && tone_schedule.is_none()
        && icon_assets.is_none()
    {
        return None;
    }

    match schema_ver {
        1 => Some(StructuredPluginTheme::V1 {
            variants,
            window_defaults,
        }),
        2 => Some(StructuredPluginTheme::V2 {
            variants,
            modes,
            window_defaults,
        }),
        _ => Some(StructuredPluginTheme::V3 {
            variants,
            modes,
            window_defaults,
            layout,
            appearance_layers,
            appearance,
            tone_schedule,
            icon_assets,
        }),
    }
}

/// Resolves an icon asset into a `theme-asset://asset/<encodedProfileId>/<encodedPath>` URL
/// (`resolveThemeIconUrl`). Returns empty string if unbound or invalid.
pub fn resolve_theme_icon_url(profile: Option<&ThemeProfileV2>, slot: ThemeIconSlot) -> String {
    let Some(profile) = profile else {
        return String::new();
    };
    if !is_valid_theme_id(&profile.id) {
        return String::new();
    }
    let Some(binding_id) = profile
        .icon_bindings
        .as_ref()
        .and_then(|map| map.get(&slot))
    else {
        return String::new();
    };
    let Some(asset) = profile.assets.as_ref().and_then(|list| {
        list.iter()
            .find(|a| a.id == *binding_id && a.r#type == ThemeAssetType::Image)
    }) else {
        return String::new();
    };
    let encoded_path = asset
        .path
        .split('/')
        .map(encode_uri_component)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "theme-asset://asset/{}/{}",
        encode_uri_component(&profile.id),
        encoded_path
    )
}

/// Enforces max `8` entries and `256 KiB` byte budget on a profile's edit history
/// (`limitThemeProfileHistory`).
pub fn limit_theme_profile_history(
    entries: &[ThemeProfileHistoryEntry],
) -> Vec<ThemeProfileHistoryEntry> {
    let mut result = Vec::new();
    let mut byte_length = 2usize;
    for entry in entries.iter().take(MAX_THEME_PROFILE_HISTORY_ENTRIES) {
        let Ok(serialized) = serde_json::to_string(entry) else {
            break;
        };
        let entry_bytes = serialized.len() + usize::from(!result.is_empty());
        if byte_length + entry_bytes > MAX_THEME_PROFILE_HISTORY_BYTES {
            break;
        }
        result.push(entry.clone());
        byte_length += entry_bytes;
    }
    result
}

/// Compares editable state of two `ThemeProfileV2` values (`themeProfilesHaveSameEditableState`).
pub fn theme_profiles_have_same_editable_state(
    first: &ThemeProfileV2,
    second: &ThemeProfileV2,
) -> bool {
    first.name == second.name
        && first.description == second.description
        && first.base_theme_id == second.base_theme_id
        && first.overrides == second.overrides
        && first.modes == second.modes
        && first.tone_schedule == second.tone_schedule
        && first.appearance_layers == second.appearance_layers
        && first.source == second.source
        && first.window_defaults == second.window_defaults
        && first.assets == second.assets
        && first.asset_bindings == second.asset_bindings
        && first.icon_bindings == second.icon_bindings
}

/// Runtime contract resolved from a plugin theme contribution (`resolvePluginThemeRuntimeContract`).
#[derive(Debug, Clone, PartialEq)]
pub struct PluginThemeRuntimeContract {
    pub layout: Option<ThemeShellLayout>,
    pub modes: ThemeModes,
    pub resolved_tokens: IndexMap<String, String>,
    pub variables: IndexMap<String, String>,
    pub uses_structured_modes: bool,
}

/// Resolves tokens, CSS variables, modes, and shell layout from a plugin theme's `variables` + `structured`.
pub fn resolve_plugin_theme_runtime_contract(
    variables_input: Option<&IndexMap<String, String>>,
    structured: Option<&StructuredPluginTheme>,
    tone: ThemeTone,
) -> PluginThemeRuntimeContract {
    let raw_variant_tokens = structured
        .and_then(|s| s.variants().for_tone(tone))
        .map(|v| &v.tokens);
    let structured_tokens = raw_variant_tokens
        .map(normalize_theme_token_overrides)
        .unwrap_or_default();
    let mut resolved_tokens = twilight_default_tokens(tone);
    for (k, v) in &structured_tokens {
        resolved_tokens.insert(k.clone(), v.clone());
    }

    let mut variables = IndexMap::new();
    if structured.is_some() {
        for (k, v) in theme_tokens_to_css_variables(&twilight_default_tokens(tone)) {
            variables.insert(k, v);
        }
    }
    if let Some(vars) = variables_input {
        for (k, v) in vars {
            variables.insert(k.clone(), v.clone());
        }
    }
    if !structured_tokens.is_empty() {
        for (k, v) in theme_tokens_to_css_variables(&resolved_tokens) {
            variables.insert(k, v);
        }
    }

    let structured_modes = structured.and_then(|s| s.modes());
    let uses_structured_modes = structured.is_some_and(|s| s.schema_version() >= 2);
    PluginThemeRuntimeContract {
        layout: structured.and_then(|s| s.layout()).cloned(),
        modes: resolve_theme_modes(structured_modes, None),
        resolved_tokens,
        variables,
        uses_structured_modes,
    }
}

/// Returns all managed `data-te-*` attribute keys declared by the host (`THEME_MANAGED_DATA_ATTRIBUTES`).
pub fn theme_managed_data_attributes() -> Vec<String> {
    let mut attrs: Vec<String> = THEME_MODE_DEFINITIONS
        .iter()
        .map(|d| d.data_attribute.to_string())
        .collect();
    for slot in THEME_VISIBILITY_SLOT_IDS {
        attrs.push(slot.data_attribute().to_string());
    }
    for attr in THEME_SHELL_MANAGED_DATA_ATTRIBUTES {
        attrs.push((*attr).to_string());
    }
    for static_attr in [
        "data-te-preset-layout",
        "data-te-liquid-glass-coverage",
        "data-te-surface-material",
        "data-te-card-custom",
    ] {
        attrs.push(static_attr.to_string());
    }
    for page in ["app", "local", "settings", "streaming", "player"] {
        attrs.push(format!("data-te-{page}-custom-background"));
        attrs.push(format!("data-te-{page}-text-tone"));
        attrs.push(format!("data-te-{page}-text-tone-source"));
        attrs.push(format!("data-te-{page}-image-fallback-tone"));
        attrs.push(format!("data-te-{page}-image-palette"));
    }
    attrs
}

// ---------------------------------------------------------------------------
// PlayerBar Preset Mode & Shared Stylesheet (`src/shared/themePlayerBar.ts`)
// ---------------------------------------------------------------------------

/// Player bar presentation geometry mode (`standard | mini | compact`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlayerBarMode {
    #[default]
    Standard,
    Mini,
    Compact,
}

const COMPACT_THEME_PRESET_IDS: &[BuiltInThemePresetId] = &[
    BuiltInThemePresetId::AuroraReference,
    BuiltInThemePresetId::ObsidianGlass,
    BuiltInThemePresetId::PaperLight,
];

const PLAYER_BAR_COLOR_VARIABLES: &[(&str, &str)] = &[
    ("playback.progress.track", "--te-player-bar-progress-track"),
    ("playback.progress.fill", "--te-player-bar-progress-fill"),
    ("playback.control.surface", "--te-player-bar-play-surface"),
    (
        "playback.control.hoverSurface",
        "--te-player-bar-play-hover-surface",
    ),
    ("playback.control.text", "--te-player-bar-play-text"),
    (
        "playback.control.hoverText",
        "--te-player-bar-play-hover-text",
    ),
];

/// Resolves preset-mandated player bar mode (`Compact` for aurora-reference / obsidian-glass /
/// paper-light, `Standard` for all other built-in & derived user profiles; `None` for plugin themes).
pub fn resolve_theme_player_bar_mode(
    selection: Option<&ThemeSelection>,
    profile: Option<&ThemeProfileV2>,
) -> Option<PlayerBarMode> {
    let selection = selection?;
    let preset_id_str = match selection {
        ThemeSelection::Plugin { .. } => return None,
        ThemeSelection::Builtin { id } => id.as_str(),
        ThemeSelection::User { .. } => {
            let p = profile?;
            if let Some(src) = &p.source {
                src.preset_id.as_str()
            } else {
                p.base_theme_id.as_str()
            }
        }
    };
    let preset_id = BuiltInThemePresetId::from_str_id(preset_id_str)?;
    if COMPACT_THEME_PRESET_IDS.contains(&preset_id) {
        Some(PlayerBarMode::Compact)
    } else {
        Some(PlayerBarMode::Standard)
    }
}

/// Emits shared explicit playback color overrides on non-built-in user profiles
/// (`explicitPlaybackColorVariables`).
pub fn explicit_playback_color_variables(
    tone: ThemeTone,
    profile: Option<&ThemeProfileV2>,
) -> IndexMap<String, String> {
    let mut variables = IndexMap::new();
    let Some(profile) = profile else {
        return variables;
    };
    if is_built_in_theme_preset_id(&profile.id) {
        return variables;
    }
    let tone_overrides = profile.overrides.for_tone(tone);
    for &(token_id, css_var) in PLAYER_BAR_COLOR_VARIABLES {
        if let Some(val) = tone_overrides.get(token_id) {
            variables.insert(css_var.to_string(), val.clone());
        }
    }
    variables
}

/// Builds the `.player-bar-shell { ... }` CSS stylesheet (`sharedPlayerBarStylesheet`).
pub fn shared_player_bar_stylesheet(tone: ThemeTone, profile: Option<&ThemeProfileV2>) -> String {
    let mut filtered_tokens = IndexMap::new();
    for def in THEME_TOKEN_DEFINITIONS {
        if def.id.starts_with("color.")
            || def.id.starts_with("surface.")
            || def.id.starts_with("typography.")
            || def.id.starts_with("playback.")
            || def.id.starts_with("shape.")
        {
            filtered_tokens.insert(def.id.to_string(), def.default_for(tone).to_string());
        }
    }
    let mut variables = theme_tokens_to_css_variables(&filtered_tokens);
    for (k, v) in explicit_playback_color_variables(tone, profile) {
        variables.insert(k, v);
    }
    let declarations = variables
        .iter()
        .map(|(k, v)| format!("{k}: {v};"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        ".player-bar-shell {{\n{declarations}\nfont-family: var(--te-font-sans);\nfont-size: var(--te-font-size-body);\ncolor: var(--te-neutral-900);\n}}"
    )
}

// ---------------------------------------------------------------------------
// Internal JSON normalizers
// ---------------------------------------------------------------------------

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_icon_bindings_json(
    value: Option<&serde_json::Value>,
    assets: &[ThemeAssetReference],
) -> Option<IndexMap<ThemeIconSlot, String>> {
    let obj = value.and_then(|v| v.as_object())?;
    let image_ids: BTreeSet<&str> = assets
        .iter()
        .filter(|a| a.r#type == ThemeAssetType::Image)
        .map(|a| a.id.as_str())
        .collect();
    let mut result = IndexMap::new();
    for (slot_key, id_val) in obj {
        if let (Some(slot), Some(id)) = (ThemeIconSlot::from_str_id(slot_key), id_val.as_str()) {
            let trimmed = id.trim();
            if image_ids.contains(trimmed) {
                result.insert(slot, trimmed.to_string());
            }
        }
    }
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

fn normalize_asset_bindings_json(
    value: Option<&serde_json::Value>,
    assets: &[ThemeAssetReference],
) -> Option<ThemeAssetBindings> {
    let obj = value.and_then(|v| v.as_object())?;
    let by_id: std::collections::HashMap<&str, ThemeAssetType> =
        assets.iter().map(|a| (a.id.as_str(), a.r#type)).collect();
    let pick = |key: &str, expected: ThemeAssetType| -> Option<String> {
        let id = obj.get(key)?.as_str()?.trim();
        if by_id.get(id).copied() == Some(expected) {
            Some(id.to_string())
        } else {
            None
        }
    };
    let bindings = ThemeAssetBindings {
        app_background: pick("appBackground", ThemeAssetType::Image),
        local_background: pick("localBackground", ThemeAssetType::Image),
        settings_background: pick("settingsBackground", ThemeAssetType::Image),
        streaming_background: pick("streamingBackground", ThemeAssetType::Image),
        player_background: pick("playerBackground", ThemeAssetType::Image),
        sans_font: pick("sansFont", ThemeAssetType::Font),
        display_font: pick("displayFont", ThemeAssetType::Font),
        rounded_font: pick("roundedFont", ThemeAssetType::Font),
    };
    if bindings == ThemeAssetBindings::default() {
        None
    } else {
        Some(bindings)
    }
}

fn normalize_window_defaults_json(
    value: Option<&serde_json::Value>,
) -> Option<ThemeWindowDefaults> {
    let obj = value.and_then(|v| v.as_object())?;
    let opt_color =
        |src: &serde_json::Map<String, serde_json::Value>, key: &str| -> Option<String> {
            let s = src.get(key)?.as_str()?.trim();
            if s.is_empty() || s.chars().count() > 80 || has_unsafe_css_value_constructs(s) {
                None
            } else {
                Some(s.to_string())
            }
        };
    let opt_text = |src: &serde_json::Map<String, serde_json::Value>,
                    key: &str,
                    max_len: usize|
     -> Option<String> {
        let s = src.get(key)?.as_str()?.trim();
        if s.is_empty() {
            None
        } else {
            Some(s.chars().take(max_len).collect())
        }
    };
    let opt_num = |src: &serde_json::Map<String, serde_json::Value>,
                   key: &str,
                   min: f64,
                   max: f64|
     -> Option<f64> {
        let n = src.get(key)?.as_f64()?;
        if n.is_finite() {
            Some(n.clamp(min, max))
        } else {
            None
        }
    };

    let mini_player =
        obj.get("miniPlayer")
            .and_then(|v| v.as_object())
            .map(|mp| ThemeMiniPlayerDefaults {
                surface_color: opt_color(mp, "surfaceColor"),
                accent_color: opt_color(mp, "accentColor"),
                primary_text_color: opt_color(mp, "primaryTextColor"),
                muted_text_color: opt_color(mp, "mutedTextColor"),
                font_family: opt_text(mp, "fontFamily", 240),
                surface_opacity: opt_num(mp, "surfaceOpacity", 40.0, 100.0),
                glass_blur: opt_num(mp, "glassBlur", 0.0, 40.0),
                corner_radius: opt_num(mp, "cornerRadius", 0.0, 36.0),
                border_width: opt_num(mp, "borderWidth", 0.0, 3.0),
                border_color: opt_color(mp, "borderColor"),
                shadow_strength: opt_num(mp, "shadowStrength", 0.0, 100.0),
                shadow_color: opt_color(mp, "shadowColor"),
            });
    let desktop_lyrics = obj
        .get("desktopLyrics")
        .and_then(|v| v.as_object())
        .map(|dl| ThemeDesktopLyricsDefaults {
            font_family: opt_text(dl, "fontFamily", 64),
            font_size: opt_num(dl, "fontSize", 12.0, 80.0),
            font_weight: opt_num(dl, "fontWeight", 100.0, 900.0),
            color: opt_color(dl, "color"),
            highlight_color: opt_color(dl, "highlightColor"),
            background_color: opt_color(dl, "backgroundColor"),
            background_opacity: opt_num(dl, "backgroundOpacity", 0.0, 100.0),
            shadow: dl.get("shadow").and_then(|v| v.as_bool()),
            shadow_blur: opt_num(dl, "shadowBlur", 0.0, 30.0),
            shadow_color: opt_color(dl, "shadowColor"),
        });

    if mini_player.is_none() && desktop_lyrics.is_none() {
        None
    } else {
        Some(ThemeWindowDefaults {
            mini_player,
            desktop_lyrics,
        })
    }
}
