//! Theme component modes (33 definitions), visibility slots (13), icon slots (62),
//! tone schedules, built-in fonts, and curated accent/background palettes.

use crate::color::{ContrastGuardMode, ThemeTone};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Default sans-serif font stack used in Twilight Echo light/dark themes.
pub const LIGHT_FONT: &str = "'Inter', 'Plus Jakarta Sans', 'MiSans', 'Microsoft YaHei UI', 'Microsoft YaHei', 'PingFang SC', 'Hiragino Sans GB', system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif";

const FALLBACK_APP_FONT_STACK: &str = "'MiSans', 'Microsoft YaHei UI', 'Microsoft YaHei', 'PingFang SC', 'Hiragino Sans GB', 'Yu Gothic UI', 'Hiragino Kaku Gothic ProN', 'Meiryo', system-ui, sans-serif";

// ---------------------------------------------------------------------------
// Built-in fonts & palettes (`src/shared/themeData.ts`, `appAccent.ts`, `appFont.ts`)
// ---------------------------------------------------------------------------

/// Built-in font category in Theme Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltInFontCategory {
    System,
    Sans,
    Serif,
    Mono,
    Display,
}

/// Built-in selectable font preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltInThemeFont {
    pub id: &'static str,
    pub label: &'static str,
    pub category: BuiltInFontCategory,
    pub value: &'static str,
}

/// All 6 built-in fonts (`BUILT_IN_THEME_FONTS`).
pub const BUILT_IN_THEME_FONTS: &[BuiltInThemeFont] = &[
    BuiltInThemeFont {
        id: "system",
        label: "系统与 MiSans",
        category: BuiltInFontCategory::System,
        value: LIGHT_FONT,
    },
    BuiltInThemeFont {
        id: "inter",
        label: "Inter",
        category: BuiltInFontCategory::Sans,
        value: "'Inter', 'MiSans', 'Microsoft YaHei UI', system-ui, sans-serif",
    },
    BuiltInThemeFont {
        id: "jakarta",
        label: "Plus Jakarta Sans",
        category: BuiltInFontCategory::Sans,
        value: "'Plus Jakarta Sans', 'MiSans', 'Microsoft YaHei UI', system-ui, sans-serif",
    },
    BuiltInThemeFont {
        id: "lora",
        label: "Lora Serif",
        category: BuiltInFontCategory::Serif,
        value: "'Lora', 'MiSans', 'Microsoft YaHei UI', Georgia, serif",
    },
    BuiltInThemeFont {
        id: "jetbrains",
        label: "JetBrains Mono",
        category: BuiltInFontCategory::Mono,
        value: "'JetBrains Mono', 'MiSans', Consolas, monospace",
    },
    BuiltInThemeFont {
        id: "space",
        label: "Space Grotesk",
        category: BuiltInFontCategory::Display,
        value: "'Space Grotesk', 'MiSans', 'Microsoft YaHei UI', system-ui, sans-serif",
    },
];

/// Named color swatch in curated Theme Studio palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePaletteEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub value: &'static str,
}

/// Curated light (`pureWhite`) accent palette swatches (16 colors).
pub const THEME_ACCENT_PALETTE_PURE_WHITE: &[ThemePaletteEntry] = &[
    ThemePaletteEntry {
        id: "blue",
        label: "湖蓝",
        value: "#2563eb",
    },
    ThemePaletteEntry {
        id: "indigo",
        label: "靛青",
        value: "#4f46e5",
    },
    ThemePaletteEntry {
        id: "violet",
        label: "紫罗兰",
        value: "#7c3aed",
    },
    ThemePaletteEntry {
        id: "fuchsia",
        label: "品红",
        value: "#c026d3",
    },
    ThemePaletteEntry {
        id: "rose",
        label: "玫瑰",
        value: "#e11d48",
    },
    ThemePaletteEntry {
        id: "red",
        label: "朱红",
        value: "#dc2626",
    },
    ThemePaletteEntry {
        id: "orange",
        label: "橙色",
        value: "#ea580c",
    },
    ThemePaletteEntry {
        id: "amber",
        label: "琥珀",
        value: "#d97706",
    },
    ThemePaletteEntry {
        id: "lime",
        label: "青柠",
        value: "#65a30d",
    },
    ThemePaletteEntry {
        id: "green",
        label: "翠绿",
        value: "#16a34a",
    },
    ThemePaletteEntry {
        id: "emerald",
        label: "祖母绿",
        value: "#059669",
    },
    ThemePaletteEntry {
        id: "teal",
        label: "蓝绿",
        value: "#0d9488",
    },
    ThemePaletteEntry {
        id: "cyan",
        label: "青色",
        value: "#0891b2",
    },
    ThemePaletteEntry {
        id: "sky",
        label: "天蓝",
        value: "#0284c7",
    },
    ThemePaletteEntry {
        id: "slate",
        label: "石板",
        value: "#475569",
    },
    ThemePaletteEntry {
        id: "graphite",
        label: "石墨",
        value: "#374151",
    },
];

/// Curated dark (`dark`) accent palette swatches (16 colors).
pub const THEME_ACCENT_PALETTE_DARK: &[ThemePaletteEntry] = &[
    ThemePaletteEntry {
        id: "amber",
        label: "琥珀",
        value: "#f59e0b",
    },
    ThemePaletteEntry {
        id: "gold",
        label: "金色",
        value: "#eab308",
    },
    ThemePaletteEntry {
        id: "orange",
        label: "橙色",
        value: "#fb923c",
    },
    ThemePaletteEntry {
        id: "coral",
        label: "珊瑚",
        value: "#fb7185",
    },
    ThemePaletteEntry {
        id: "rose",
        label: "玫瑰",
        value: "#f43f5e",
    },
    ThemePaletteEntry {
        id: "pink",
        label: "粉色",
        value: "#ec4899",
    },
    ThemePaletteEntry {
        id: "fuchsia",
        label: "品红",
        value: "#d946ef",
    },
    ThemePaletteEntry {
        id: "violet",
        label: "紫罗兰",
        value: "#a78bfa",
    },
    ThemePaletteEntry {
        id: "indigo",
        label: "靛青",
        value: "#818cf8",
    },
    ThemePaletteEntry {
        id: "blue",
        label: "亮蓝",
        value: "#60a5fa",
    },
    ThemePaletteEntry {
        id: "sky",
        label: "天蓝",
        value: "#38bdf8",
    },
    ThemePaletteEntry {
        id: "cyan",
        label: "青色",
        value: "#22d3ee",
    },
    ThemePaletteEntry {
        id: "teal",
        label: "蓝绿",
        value: "#2dd4bf",
    },
    ThemePaletteEntry {
        id: "emerald",
        label: "祖母绿",
        value: "#34d399",
    },
    ThemePaletteEntry {
        id: "green",
        label: "翠绿",
        value: "#4ade80",
    },
    ThemePaletteEntry {
        id: "lime",
        label: "青柠",
        value: "#a3e635",
    },
];

/// Curated light (`pureWhite`) background palette swatches (16 colors).
pub const THEME_BACKGROUND_PALETTE_PURE_WHITE: &[ThemePaletteEntry] = &[
    ThemePaletteEntry {
        id: "paper",
        label: "纸白",
        value: "#f4f4f7",
    },
    ThemePaletteEntry {
        id: "snow",
        label: "雪白",
        value: "#f8fafc",
    },
    ThemePaletteEntry {
        id: "mist",
        label: "雾灰",
        value: "#f1f5f9",
    },
    ThemePaletteEntry {
        id: "blue-mist",
        label: "蓝雾",
        value: "#eff6ff",
    },
    ThemePaletteEntry {
        id: "indigo-mist",
        label: "靛雾",
        value: "#eef2ff",
    },
    ThemePaletteEntry {
        id: "violet-mist",
        label: "紫雾",
        value: "#f5f3ff",
    },
    ThemePaletteEntry {
        id: "rose-mist",
        label: "玫瑰雾",
        value: "#fff1f2",
    },
    ThemePaletteEntry {
        id: "amber-mist",
        label: "暖雾",
        value: "#fffbeb",
    },
    ThemePaletteEntry {
        id: "green-mist",
        label: "绿雾",
        value: "#f0fdf4",
    },
    ThemePaletteEntry {
        id: "teal-mist",
        label: "青雾",
        value: "#f0fdfa",
    },
    ThemePaletteEntry {
        id: "cyan-mist",
        label: "天青雾",
        value: "#ecfeff",
    },
    ThemePaletteEntry {
        id: "warm-gray",
        label: "暖灰",
        value: "#fafaf9",
    },
    ThemePaletteEntry {
        id: "pearl",
        label: "珍珠",
        value: "#f5f5f4",
    },
    ThemePaletteEntry {
        id: "lavender",
        label: "薰衣草",
        value: "#faf5ff",
    },
    ThemePaletteEntry {
        id: "blush",
        label: "浅绯",
        value: "#fdf2f8",
    },
    ThemePaletteEntry {
        id: "mint",
        label: "薄荷",
        value: "#ecfdf5",
    },
];

/// Curated dark (`dark`) background palette swatches (16 colors).
pub const THEME_BACKGROUND_PALETTE_DARK: &[ThemePaletteEntry] = &[
    ThemePaletteEntry {
        id: "charcoal",
        label: "炭黑",
        value: "#17181a",
    },
    ThemePaletteEntry {
        id: "ink",
        label: "墨黑",
        value: "#111214",
    },
    ThemePaletteEntry {
        id: "black",
        label: "纯黑",
        value: "#09090b",
    },
    ThemePaletteEntry {
        id: "slate",
        label: "深石板",
        value: "#0f172a",
    },
    ThemePaletteEntry {
        id: "navy",
        label: "深海",
        value: "#111827",
    },
    ThemePaletteEntry {
        id: "indigo",
        label: "夜靛",
        value: "#17172a",
    },
    ThemePaletteEntry {
        id: "violet",
        label: "夜紫",
        value: "#1d1728",
    },
    ThemePaletteEntry {
        id: "plum",
        label: "暗梅",
        value: "#24161f",
    },
    ThemePaletteEntry {
        id: "wine",
        label: "酒红",
        value: "#281719",
    },
    ThemePaletteEntry {
        id: "umber",
        label: "暗褐",
        value: "#241c16",
    },
    ThemePaletteEntry {
        id: "olive",
        label: "暗橄榄",
        value: "#1d2117",
    },
    ThemePaletteEntry {
        id: "forest",
        label: "暗林",
        value: "#14211a",
    },
    ThemePaletteEntry {
        id: "teal",
        label: "暗青",
        value: "#122322",
    },
    ThemePaletteEntry {
        id: "cyan",
        label: "暗天青",
        value: "#102129",
    },
    ThemePaletteEntry {
        id: "steel",
        label: "钢蓝",
        value: "#17202a",
    },
    ThemePaletteEntry {
        id: "graphite",
        label: "石墨",
        value: "#1c1c1f",
    },
];

/// Returns curated accent palette entries for `tone`.
pub const fn theme_accent_palettes(tone: ThemeTone) -> &'static [ThemePaletteEntry] {
    match tone {
        ThemeTone::PureWhite => THEME_ACCENT_PALETTE_PURE_WHITE,
        ThemeTone::Dark => THEME_ACCENT_PALETTE_DARK,
    }
}

/// Returns curated background palette entries for `tone`.
pub const fn theme_background_palettes(tone: ThemeTone) -> &'static [ThemePaletteEntry] {
    match tone {
        ThemeTone::PureWhite => THEME_BACKGROUND_PALETTE_PURE_WHITE,
        ThemeTone::Dark => THEME_BACKGROUND_PALETTE_DARK,
    }
}

/// Global settings named accent colors (`src/shared/appAccent.ts`).
pub const APP_ACCENT_COLORS: &[(&str, &str)] = &[
    ("violet", "#8b5cf6"),
    ("blue", "#2563eb"),
    ("emerald", "#10b981"),
    ("rose", "#e11d48"),
    ("amber", "#f59e0b"),
    ("slate", "#334155"),
];

/// Resolves a named settings accent preset (e.g. `"violet"`) or returns the trimmed literal.
pub fn resolve_app_accent_color(color: &str) -> String {
    for &(name, hex) in APP_ACCENT_COLORS {
        if name == color {
            return hex.to_string();
        }
    }
    color.trim().to_string()
}

/// Normalizes a settings accent color (`violet`/`blue`/etc. or `#rrggbb`), falling back to `fallback`.
pub fn normalize_app_accent_color(raw: Option<&str>, fallback: &str) -> String {
    let trimmed = raw.unwrap_or("").trim();
    if APP_ACCENT_COLORS.iter().any(|&(name, _)| name == trimmed) {
        return trimmed.to_string();
    }
    let candidate = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if candidate.len() == 6 && candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
        return format!("#{}", candidate.to_ascii_lowercase());
    }
    fallback.to_string()
}

/// Built-in global UI font choices (`APP_FONT_FAMILIES` in `src/shared/appFont.ts`).
pub const APP_FONT_FAMILIES: &[&str] = &["system", "inter", "lxgw", "sarasa", "comic"];

/// Normalizes a global UI font setting (`"system"`, built-in id, or `"local:<name>"`).
pub fn normalize_app_font_family(value: Option<&str>) -> String {
    let Some(raw) = value else {
        return "system".to_string();
    };
    if let Some(local_name) = raw.strip_prefix("local:") {
        let trimmed = local_name.trim();
        let char_count = local_name.chars().count();
        if (1..=96).contains(&char_count)
            && !trimmed.is_empty()
            && !raw.chars().any(|c| {
                ['"', '\'', '\\', ';', '{', '}'].contains(&c)
                    || (c as u32) < 32
                    || (c as u32) == 127
            })
        {
            return format!("local:{trimmed}");
        }
    }
    let trimmed = raw.trim();
    if APP_FONT_FAMILIES.contains(&trimmed) {
        trimmed.to_string()
    } else {
        "system".to_string()
    }
}

/// Font rendering hint (`auto | crisp | smooth`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppFontRendering {
    #[default]
    Auto,
    Crisp,
    Smooth,
}

/// Normalizes a raw font-rendering value.
pub fn normalize_app_font_rendering(raw: Option<&str>) -> AppFontRendering {
    match raw {
        Some("crisp") => AppFontRendering::Crisp,
        Some("smooth") => AppFontRendering::Smooth,
        _ => AppFontRendering::Auto,
    }
}

/// Resolves `--te-font-*` stack variables for global font setting (`"system"`, `"inter"`,
/// `"lxgw"`, `"sarasa"`, `"comic"`, or `"local:<Font Name>"`). Returns empty map for `"system"`.
pub fn app_font_css_variables(family: Option<&str>) -> IndexMap<String, String> {
    let Some(stack) = resolve_app_font_stack(family) else {
        return IndexMap::new();
    };
    let mut vars = IndexMap::new();
    vars.insert("--te-font-sans".into(), stack.clone());
    vars.insert("--te-font-display".into(), stack.clone());
    vars.insert("--te-font-rounded".into(), stack);
    vars
}

/// Resolves `resolveAppFontStack` (`None` means leave theme typography untouched).
pub fn resolve_app_font_stack(value: Option<&str>) -> Option<String> {
    let normalized = normalize_app_font_family(value);
    if normalized == "system" {
        return None;
    }
    if let Some(local_name) = normalized.strip_prefix("local:") {
        return Some(format!("\"{local_name}\", {FALLBACK_APP_FONT_STACK}"));
    }
    match normalized.as_str() {
        "inter" => Some(format!(
            "'Inter', 'Plus Jakarta Sans', 'Roboto', {FALLBACK_APP_FONT_STACK}"
        )),
        "lxgw" => Some(format!(
            "'LXGW WenKai', 'LXGW WenKai GB', '霞鹜文楷', 'KaiTi', 'STKaiti', {FALLBACK_APP_FONT_STACK}"
        )),
        "sarasa" => Some(format!(
            "'Sarasa Gothic SC', 'Sarasa Gothic', '更纱黑体 SC', {FALLBACK_APP_FONT_STACK}"
        )),
        "comic" => Some(format!(
            "'Comic Sans MS', 'Comic Sans', {FALLBACK_APP_FONT_STACK}"
        )),
        _ => None,
    }
}

/// Emits font rendering CSS variables (`--te-font-stroke`, `--te-font-smoothing`, `--te-font-rendering`, `--te-font-numeric-variant`).
pub fn app_font_rendering_css_variables(mode: AppFontRendering) -> IndexMap<String, String> {
    let mut vars = IndexMap::new();
    vars.insert(
        "--te-font-stroke".into(),
        match mode {
            AppFontRendering::Crisp => "0.2px".into(),
            _ => "0px".into(),
        },
    );
    vars.insert(
        "--te-font-smoothing".into(),
        match mode {
            AppFontRendering::Smooth => "antialiased".into(),
            _ => "auto".into(),
        },
    );
    vars.insert(
        "--te-font-rendering".into(),
        match mode {
            AppFontRendering::Auto => "auto".into(),
            _ => "optimizeLegibility".into(),
        },
    );
    vars.insert("--te-font-numeric-variant".into(), "tabular-nums".into());
    vars
}

// ---------------------------------------------------------------------------
// 13 Visibility Slots (`THEME_VISIBILITY_SLOT_IDS`)
// ---------------------------------------------------------------------------

/// All 13 optional UI chrome visibility toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeVisibilitySlotId {
    PlayerAlbumArtist,
    PlayerArtwork,
    PlayerTrackMenu,
    PlayerMiscIcons,
    PlayerDuration,
    PlayerWaveform,
    PlayerTrackInfo,
    EqualizerGrid,
    EqualizerFrequencyGuides,
    EqualizerSpectrum,
    PreviousButton,
    NextButton,
    MiniPlayerArtwork,
}

impl ThemeVisibilitySlotId {
    /// Canonical camelCase slot identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlayerAlbumArtist => "playerAlbumArtist",
            Self::PlayerArtwork => "playerArtwork",
            Self::PlayerTrackMenu => "playerTrackMenu",
            Self::PlayerMiscIcons => "playerMiscIcons",
            Self::PlayerDuration => "playerDuration",
            Self::PlayerWaveform => "playerWaveform",
            Self::PlayerTrackInfo => "playerTrackInfo",
            Self::EqualizerGrid => "equalizerGrid",
            Self::EqualizerFrequencyGuides => "equalizerFrequencyGuides",
            Self::EqualizerSpectrum => "equalizerSpectrum",
            Self::PreviousButton => "previousButton",
            Self::NextButton => "nextButton",
            Self::MiniPlayerArtwork => "miniPlayerArtwork",
        }
    }

    /// Kebab-case DOM attribute (`data-te-visible-*`).
    pub const fn data_attribute(self) -> &'static str {
        match self {
            Self::PlayerAlbumArtist => "data-te-visible-player-album-artist",
            Self::PlayerArtwork => "data-te-visible-player-artwork",
            Self::PlayerTrackMenu => "data-te-visible-player-track-menu",
            Self::PlayerMiscIcons => "data-te-visible-player-misc-icons",
            Self::PlayerDuration => "data-te-visible-player-duration",
            Self::PlayerWaveform => "data-te-visible-player-waveform",
            Self::PlayerTrackInfo => "data-te-visible-player-track-info",
            Self::EqualizerGrid => "data-te-visible-equalizer-grid",
            Self::EqualizerFrequencyGuides => "data-te-visible-equalizer-frequency-guides",
            Self::EqualizerSpectrum => "data-te-visible-equalizer-spectrum",
            Self::PreviousButton => "data-te-visible-previous-button",
            Self::NextButton => "data-te-visible-next-button",
            Self::MiniPlayerArtwork => "data-te-visible-mini-player-artwork",
        }
    }

    /// Parses a visibility slot ID string.
    pub fn from_str_id(id: &str) -> Option<Self> {
        THEME_VISIBILITY_SLOT_IDS
            .iter()
            .copied()
            .find(|slot| slot.as_str() == id)
    }
}

/// Ordered array of all 13 `THEME_VISIBILITY_SLOT_IDS`.
pub const THEME_VISIBILITY_SLOT_IDS: &[ThemeVisibilitySlotId] = &[
    ThemeVisibilitySlotId::PlayerAlbumArtist,
    ThemeVisibilitySlotId::PlayerArtwork,
    ThemeVisibilitySlotId::PlayerTrackMenu,
    ThemeVisibilitySlotId::PlayerMiscIcons,
    ThemeVisibilitySlotId::PlayerDuration,
    ThemeVisibilitySlotId::PlayerWaveform,
    ThemeVisibilitySlotId::PlayerTrackInfo,
    ThemeVisibilitySlotId::EqualizerGrid,
    ThemeVisibilitySlotId::EqualizerFrequencyGuides,
    ThemeVisibilitySlotId::EqualizerSpectrum,
    ThemeVisibilitySlotId::PreviousButton,
    ThemeVisibilitySlotId::NextButton,
    ThemeVisibilitySlotId::MiniPlayerArtwork,
];

// ---------------------------------------------------------------------------
// 33 Component Modes (`THEME_MODE_DEFINITIONS` & `ThemeModes`)
// ---------------------------------------------------------------------------

/// Definition metadata for one of the 33 component theme modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeModeDefinition {
    /// Dotted ID (`domain.key`, e.g. `"appearance.accentSource"`).
    pub id: &'static str,
    /// Associated HTML data attribute (`data-te-*`).
    pub data_attribute: &'static str,
    /// Human-readable Chinese label.
    pub label: &'static str,
    /// Exhaustive list of supported string option values.
    pub options: &'static [&'static str],
    /// Default option string.
    pub default_value: &'static str,
}

/// All 33 canonical `THEME_MODE_DEFINITIONS` from `src/shared/themePresets.ts`.
pub const THEME_MODE_DEFINITIONS: &[ThemeModeDefinition] = &[
    ThemeModeDefinition {
        id: "appearance.accentSource",
        data_attribute: "data-te-accent-source",
        label: "强调色来源",
        options: &["fixed", "cover"],
        default_value: "fixed",
    },
    ThemeModeDefinition {
        id: "appearance.backgroundTreatment",
        data_attribute: "data-te-background-treatment",
        label: "背景处理",
        options: &["solid", "gradient", "cover-blur", "image"],
        default_value: "solid",
    },
    ThemeModeDefinition {
        id: "appearance.toneScheduling",
        data_attribute: "data-te-tone-scheduling",
        label: "明暗调度",
        options: &["manual", "system", "timed"],
        default_value: "manual",
    },
    ThemeModeDefinition {
        id: "appearance.contrastGuard",
        data_attribute: "data-te-contrast-guard",
        label: "对比度保护",
        options: &["off", "warn", "enforce"],
        default_value: "warn",
    },
    ThemeModeDefinition {
        id: "appearance.effectsMode",
        data_attribute: "data-te-effects-mode",
        label: "特效模式",
        options: &["full", "reduced"],
        default_value: "full",
    },
    ThemeModeDefinition {
        id: "navigation.style",
        data_attribute: "data-te-navigation-style",
        label: "导航样式",
        options: &["expanded", "compact", "rail"],
        default_value: "expanded",
    },
    ThemeModeDefinition {
        id: "navigation.iconScale",
        data_attribute: "data-te-navigation-icon-scale",
        label: "导航图标大小",
        options: &["sm", "md", "lg"],
        default_value: "md",
    },
    ThemeModeDefinition {
        id: "navigation.logo",
        data_attribute: "data-te-navigation-logo",
        label: "导航品牌标识",
        options: &["show", "hide"],
        default_value: "hide",
    },
    ThemeModeDefinition {
        id: "library.density",
        data_attribute: "data-te-library-density",
        label: "媒体库密度",
        options: &["comfortable", "compact"],
        default_value: "comfortable",
    },
    ThemeModeDefinition {
        id: "library.selection",
        data_attribute: "data-te-library-selection",
        label: "媒体库选中样式",
        options: &["fill", "stroke"],
        default_value: "fill",
    },
    ThemeModeDefinition {
        id: "library.titleOverlay",
        data_attribute: "data-te-library-title-overlay",
        label: "媒体库标题叠层",
        options: &["off", "on"],
        default_value: "off",
    },
    ThemeModeDefinition {
        id: "player.layout",
        data_attribute: "data-te-player-layout",
        label: "播放器布局",
        options: &["standard", "full-cover", "lyrics-focus", "split", "minimal"],
        default_value: "standard",
    },
    ThemeModeDefinition {
        id: "player.backdrop",
        data_attribute: "data-te-player-backdrop",
        label: "播放页背景模式",
        options: &["follow", "cover-blur", "fluid", "solid", "image"],
        default_value: "follow",
    },
    ThemeModeDefinition {
        id: "player.controls",
        data_attribute: "data-te-player-controls",
        label: "播放器控制区",
        options: &["standard", "pro"],
        default_value: "standard",
    },
    ThemeModeDefinition {
        id: "player.titleAlign",
        data_attribute: "data-te-player-title-align",
        label: "播放器标题对齐",
        options: &["left", "center"],
        default_value: "left",
    },
    ThemeModeDefinition {
        id: "player.lyricsAlign",
        data_attribute: "data-te-player-lyrics-align",
        label: "播放页歌词对齐",
        options: &["follow", "left", "center", "right"],
        default_value: "follow",
    },
    ThemeModeDefinition {
        id: "player.lyricHighlight",
        data_attribute: "data-te-player-lyric-highlight",
        label: "当前歌词底板样式",
        options: &["minimal", "surface", "glow"],
        default_value: "minimal",
    },
    ThemeModeDefinition {
        id: "player.timeStyle",
        data_attribute: "data-te-player-time-style",
        label: "播放页顶部胶囊",
        options: &["pill", "minimal", "glass"],
        default_value: "pill",
    },
    ThemeModeDefinition {
        id: "player.stageAlign",
        data_attribute: "data-te-player-stage-align",
        label: "播放舞台垂直对齐",
        options: &["center", "top", "bottom"],
        default_value: "center",
    },
    ThemeModeDefinition {
        id: "player.progress",
        data_attribute: "data-te-player-progress",
        label: "进度条样式",
        options: &["line", "ring", "solid", "spectrum"],
        default_value: "line",
    },
    ThemeModeDefinition {
        id: "artwork.frame",
        data_attribute: "data-te-artwork-frame",
        label: "封面边框",
        options: &[
            "borderless",
            "subtle-ring",
            "glass-frame",
            "vinyl",
            "polaroid",
        ],
        default_value: "borderless",
    },
    ThemeModeDefinition {
        id: "artwork.spin",
        data_attribute: "data-te-artwork-spin",
        label: "封面旋转",
        options: &["off", "on"],
        default_value: "off",
    },
    ThemeModeDefinition {
        id: "artwork.transition",
        data_attribute: "data-te-artwork-transition",
        label: "封面切换动画",
        options: &["fade", "slide", "none"],
        default_value: "fade",
    },
    ThemeModeDefinition {
        id: "artwork.shadow",
        data_attribute: "data-te-artwork-shadow",
        label: "封面阴影",
        options: &["on", "off"],
        default_value: "on",
    },
    ThemeModeDefinition {
        id: "equalizer.panel",
        data_attribute: "data-te-equalizer-panel",
        label: "均衡器面板",
        options: &["neutral", "tinted", "glass"],
        default_value: "neutral",
    },
    ThemeModeDefinition {
        id: "equalizer.slider",
        data_attribute: "data-te-equalizer-slider",
        label: "均衡器滑杆",
        options: &["ring", "solid"],
        default_value: "ring",
    },
    ThemeModeDefinition {
        id: "equalizer.knob",
        data_attribute: "data-te-equalizer-knob",
        label: "旋钮指示",
        options: &["line", "dot"],
        default_value: "line",
    },
    ThemeModeDefinition {
        id: "equalizer.spectrum",
        data_attribute: "data-te-equalizer-spectrum",
        label: "频谱视图",
        options: &["bars", "line", "area"],
        default_value: "line",
    },
    ThemeModeDefinition {
        id: "equalizer.button",
        data_attribute: "data-te-equalizer-button",
        label: "均衡器按钮",
        options: &["soft", "outline", "solid"],
        default_value: "soft",
    },
    ThemeModeDefinition {
        id: "icons.family",
        data_attribute: "data-te-icon-family",
        label: "图标风格",
        options: &["outline", "rounded", "filled"],
        default_value: "outline",
    },
    ThemeModeDefinition {
        id: "typography.titleCase",
        data_attribute: "data-te-title-case",
        label: "标题大小写",
        options: &["preserve", "uppercase"],
        default_value: "preserve",
    },
    ThemeModeDefinition {
        id: "typography.lyricAccent",
        data_attribute: "data-te-lyric-accent",
        label: "高亮歌词强调色",
        options: &["off", "accent"],
        default_value: "off",
    },
    ThemeModeDefinition {
        id: "typography.titleColor",
        data_attribute: "data-te-title-color",
        label: "标题渐变染色",
        options: &["off", "track", "artist-album"],
        default_value: "off",
    },
];

// Strongly-typed mode value enums (`src/shared/theme.ts:181-213`).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeAppearanceAccentSource {
    #[default]
    Fixed,
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeBackgroundTreatment {
    #[default]
    Solid,
    Gradient,
    CoverBlur,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeToneScheduling {
    #[default]
    Manual,
    System,
    Timed,
}

pub type ThemeContrastGuard = ContrastGuardMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEffectsMode {
    #[default]
    Full,
    Reduced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeNavigationStyle {
    #[default]
    Expanded,
    Compact,
    Rail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeIconScale {
    Sm,
    #[default]
    Md,
    Lg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeNavigationLogo {
    Show,
    #[default]
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLibraryDensity {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLibrarySelection {
    #[default]
    Fill,
    Stroke,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLibraryTitleOverlay {
    #[default]
    Off,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerLayout {
    #[default]
    Standard,
    FullCover,
    LyricsFocus,
    Split,
    Minimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerBackdrop {
    #[default]
    Follow,
    CoverBlur,
    Fluid,
    Solid,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerControls {
    #[default]
    Standard,
    Pro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerTitleAlign {
    #[default]
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerLyricsAlign {
    #[default]
    Follow,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerLyricHighlight {
    #[default]
    Minimal,
    Surface,
    Glow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerTimeStyle {
    #[default]
    Pill,
    Minimal,
    Glass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerStageAlign {
    #[default]
    Center,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePlayerProgressStyle {
    #[default]
    Line,
    Ring,
    Solid,
    Spectrum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeArtworkFrame {
    #[default]
    Borderless,
    SubtleRing,
    GlassFrame,
    Vinyl,
    Polaroid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeArtworkSpin {
    #[default]
    Off,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeArtworkTransition {
    #[default]
    Fade,
    Slide,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeArtworkShadow {
    #[default]
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEqualizerPanelStyle {
    #[default]
    Neutral,
    Tinted,
    Glass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEqualizerSliderStyle {
    #[default]
    Ring,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEqualizerKnobIndicator {
    #[default]
    Line,
    Dot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEqualizerSpectrumStyle {
    Bars,
    #[default]
    Line,
    Area,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeEqualizerButtonStyle {
    #[default]
    Soft,
    Outline,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeIconFamily {
    #[default]
    Outline,
    Rounded,
    Filled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeTitleCase {
    #[default]
    Preserve,
    Uppercase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeLyricAccent {
    #[default]
    Off,
    Accent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeTitleColorStyle {
    #[default]
    Off,
    Track,
    ArtistAlbum,
}

macro_rules! mode_str_impl {
    ($ty:ty, { $($variant:ident => $s:literal),+ $(,)? }) => {
        impl $ty {
            /// Returns the canonical wire/attribute string representation.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $s),+
                }
            }

            /// Parses a mode option string if recognized.
            pub fn from_str_option(value: &str) -> Option<Self> {
                match value {
                    $($s => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

mode_str_impl!(ThemeAppearanceAccentSource, { Fixed => "fixed", Cover => "cover" });
mode_str_impl!(ThemeBackgroundTreatment, {
    Solid => "solid",
    Gradient => "gradient",
    CoverBlur => "cover-blur",
    Image => "image"
});
mode_str_impl!(ThemeToneScheduling, { Manual => "manual", System => "system", Timed => "timed" });
mode_str_impl!(ContrastGuardMode, { Off => "off", Warn => "warn", Enforce => "enforce" });
mode_str_impl!(ThemeEffectsMode, { Full => "full", Reduced => "reduced" });
mode_str_impl!(ThemeNavigationStyle, { Expanded => "expanded", Compact => "compact", Rail => "rail" });
mode_str_impl!(ThemeIconScale, { Sm => "sm", Md => "md", Lg => "lg" });
mode_str_impl!(ThemeNavigationLogo, { Show => "show", Hide => "hide" });
mode_str_impl!(ThemeLibraryDensity, { Comfortable => "comfortable", Compact => "compact" });
mode_str_impl!(ThemeLibrarySelection, { Fill => "fill", Stroke => "stroke" });
mode_str_impl!(ThemeLibraryTitleOverlay, { Off => "off", On => "on" });
mode_str_impl!(ThemePlayerLayout, {
    Standard => "standard",
    FullCover => "full-cover",
    LyricsFocus => "lyrics-focus",
    Split => "split",
    Minimal => "minimal"
});
mode_str_impl!(ThemePlayerBackdrop, {
    Follow => "follow",
    CoverBlur => "cover-blur",
    Fluid => "fluid",
    Solid => "solid",
    Image => "image"
});
mode_str_impl!(ThemePlayerControls, { Standard => "standard", Pro => "pro" });
mode_str_impl!(ThemePlayerTitleAlign, { Left => "left", Center => "center" });
mode_str_impl!(ThemePlayerLyricsAlign, {
    Follow => "follow",
    Left => "left",
    Center => "center",
    Right => "right"
});
mode_str_impl!(ThemePlayerLyricHighlight, { Minimal => "minimal", Surface => "surface", Glow => "glow" });
mode_str_impl!(ThemePlayerTimeStyle, { Pill => "pill", Minimal => "minimal", Glass => "glass" });
mode_str_impl!(ThemePlayerStageAlign, { Center => "center", Top => "top", Bottom => "bottom" });
mode_str_impl!(ThemePlayerProgressStyle, {
    Line => "line",
    Ring => "ring",
    Solid => "solid",
    Spectrum => "spectrum"
});
mode_str_impl!(ThemeArtworkFrame, {
    Borderless => "borderless",
    SubtleRing => "subtle-ring",
    GlassFrame => "glass-frame",
    Vinyl => "vinyl",
    Polaroid => "polaroid"
});
mode_str_impl!(ThemeArtworkSpin, { Off => "off", On => "on" });
mode_str_impl!(ThemeArtworkTransition, { Fade => "fade", Slide => "slide", None => "none" });
mode_str_impl!(ThemeArtworkShadow, { On => "on", Off => "off" });
mode_str_impl!(ThemeEqualizerPanelStyle, { Neutral => "neutral", Tinted => "tinted", Glass => "glass" });
mode_str_impl!(ThemeEqualizerSliderStyle, { Ring => "ring", Solid => "solid" });
mode_str_impl!(ThemeEqualizerKnobIndicator, { Line => "line", Dot => "dot" });
mode_str_impl!(ThemeEqualizerSpectrumStyle, { Bars => "bars", Line => "line", Area => "area" });
mode_str_impl!(ThemeEqualizerButtonStyle, { Soft => "soft", Outline => "outline", Solid => "solid" });
mode_str_impl!(ThemeIconFamily, { Outline => "outline", Rounded => "rounded", Filled => "filled" });
mode_str_impl!(ThemeTitleCase, { Preserve => "preserve", Uppercase => "uppercase" });
mode_str_impl!(ThemeLyricAccent, { Off => "off", Accent => "accent" });
mode_str_impl!(ThemeTitleColorStyle, { Off => "off", Track => "track", ArtistAlbum => "artist-album" });

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent_source: Option<ThemeAppearanceAccentSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_treatment: Option<ThemeBackgroundTreatment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone_scheduling: Option<ThemeToneScheduling>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast_guard: Option<ThemeContrastGuard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects_mode: Option<ThemeEffectsMode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NavigationModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<ThemeNavigationStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_scale: Option<ThemeIconScale>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<ThemeNavigationLogo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<ThemeLibraryDensity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<ThemeLibrarySelection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_overlay: Option<ThemeLibraryTitleOverlay>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<ThemePlayerLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<ThemePlayerBackdrop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controls: Option<ThemePlayerControls>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_align: Option<ThemePlayerTitleAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyrics_align: Option<ThemePlayerLyricsAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyric_highlight: Option<ThemePlayerLyricHighlight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_style: Option<ThemePlayerTimeStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage_align: Option<ThemePlayerStageAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ThemePlayerProgressStyle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<ThemeArtworkFrame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spin: Option<ThemeArtworkSpin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transition: Option<ThemeArtworkTransition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ThemeArtworkShadow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EqualizerModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<ThemeEqualizerPanelStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slider: Option<ThemeEqualizerSliderStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knob: Option<ThemeEqualizerKnobIndicator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spectrum: Option<ThemeEqualizerSpectrumStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<ThemeEqualizerButtonStyle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IconModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<ThemeIconFamily>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TypographyModeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_case: Option<ThemeTitleCase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyric_accent: Option<ThemeLyricAccent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_color: Option<ThemeTitleColorStyle>,
}

/// All 33 mode switches + 13 visibility toggles stored on a preset, profile, or plugin theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemeModes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance: Option<AppearanceModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation: Option<NavigationModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artwork: Option<ArtworkModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equalizer: Option<EqualizerModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icons: Option<IconModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typography: Option<TypographyModeSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<IndexMap<ThemeVisibilitySlotId, bool>>,
}

impl ThemeModes {
    /// Returns true if no mode or visibility slot is set.
    pub fn is_empty(&self) -> bool {
        self.appearance.is_none()
            && self.navigation.is_none()
            && self.library.is_none()
            && self.player.is_none()
            && self.artwork.is_none()
            && self.equalizer.is_none()
            && self.icons.is_none()
            && self.typography.is_none()
            && self.visibility.as_ref().is_none_or(IndexMap::is_empty)
    }
}

/// Returns the complete baseline `DEFAULT_THEME_MODES` with all 33 mode fields and 13 `true` visibility slots.
pub fn default_theme_modes() -> ThemeModes {
    let mut visibility = IndexMap::new();
    for &slot in THEME_VISIBILITY_SLOT_IDS {
        visibility.insert(slot, true);
    }
    ThemeModes {
        appearance: Some(AppearanceModeSettings {
            accent_source: Some(ThemeAppearanceAccentSource::Fixed),
            background_treatment: Some(ThemeBackgroundTreatment::Solid),
            tone_scheduling: Some(ThemeToneScheduling::Manual),
            contrast_guard: Some(ContrastGuardMode::Warn),
            effects_mode: Some(ThemeEffectsMode::Full),
        }),
        navigation: Some(NavigationModeSettings {
            style: Some(ThemeNavigationStyle::Expanded),
            icon_scale: Some(ThemeIconScale::Md),
            logo: Some(ThemeNavigationLogo::Hide),
        }),
        library: Some(LibraryModeSettings {
            density: Some(ThemeLibraryDensity::Comfortable),
            selection: Some(ThemeLibrarySelection::Fill),
            title_overlay: Some(ThemeLibraryTitleOverlay::Off),
        }),
        player: Some(PlayerModeSettings {
            layout: Some(ThemePlayerLayout::Standard),
            backdrop: Some(ThemePlayerBackdrop::Follow),
            controls: Some(ThemePlayerControls::Standard),
            title_align: Some(ThemePlayerTitleAlign::Left),
            lyrics_align: Some(ThemePlayerLyricsAlign::Follow),
            lyric_highlight: Some(ThemePlayerLyricHighlight::Minimal),
            time_style: Some(ThemePlayerTimeStyle::Pill),
            stage_align: Some(ThemePlayerStageAlign::Center),
            progress: Some(ThemePlayerProgressStyle::Line),
        }),
        artwork: Some(ArtworkModeSettings {
            frame: Some(ThemeArtworkFrame::Borderless),
            spin: Some(ThemeArtworkSpin::Off),
            transition: Some(ThemeArtworkTransition::Fade),
            shadow: Some(ThemeArtworkShadow::On),
        }),
        equalizer: Some(EqualizerModeSettings {
            panel: Some(ThemeEqualizerPanelStyle::Neutral),
            slider: Some(ThemeEqualizerSliderStyle::Ring),
            knob: Some(ThemeEqualizerKnobIndicator::Line),
            spectrum: Some(ThemeEqualizerSpectrumStyle::Line),
            button: Some(ThemeEqualizerButtonStyle::Soft),
        }),
        icons: Some(IconModeSettings {
            family: Some(ThemeIconFamily::Outline),
        }),
        typography: Some(TypographyModeSettings {
            title_case: Some(ThemeTitleCase::Preserve),
            lyric_accent: Some(ThemeLyricAccent::Off),
            title_color: Some(ThemeTitleColorStyle::Off),
        }),
        visibility: Some(visibility),
    }
}

/// Normalizes an untrusted JSON object into sparse `ThemeModes`, stripping unsupported options.
pub fn normalize_theme_modes_json(value: &serde_json::Value) -> ThemeModes {
    let Some(obj) = value.as_object() else {
        return ThemeModes::default();
    };
    let mut out = ThemeModes::default();

    if let Some(sec) = obj.get("appearance").and_then(|v| v.as_object()) {
        let mut s = AppearanceModeSettings::default();
        s.accent_source = sec
            .get("accentSource")
            .and_then(|v| v.as_str())
            .and_then(ThemeAppearanceAccentSource::from_str_option);
        s.background_treatment = sec
            .get("backgroundTreatment")
            .and_then(|v| v.as_str())
            .and_then(ThemeBackgroundTreatment::from_str_option);
        s.tone_scheduling = sec
            .get("toneScheduling")
            .and_then(|v| v.as_str())
            .and_then(ThemeToneScheduling::from_str_option);
        s.contrast_guard = sec
            .get("contrastGuard")
            .and_then(|v| v.as_str())
            .and_then(ContrastGuardMode::from_str_option);
        s.effects_mode = sec
            .get("effectsMode")
            .and_then(|v| v.as_str())
            .and_then(ThemeEffectsMode::from_str_option);
        if s != AppearanceModeSettings::default() {
            out.appearance = Some(s);
        }
    }
    if let Some(sec) = obj.get("navigation").and_then(|v| v.as_object()) {
        let mut s = NavigationModeSettings::default();
        s.style = sec
            .get("style")
            .and_then(|v| v.as_str())
            .and_then(ThemeNavigationStyle::from_str_option);
        s.icon_scale = sec
            .get("iconScale")
            .and_then(|v| v.as_str())
            .and_then(ThemeIconScale::from_str_option);
        s.logo = sec
            .get("logo")
            .and_then(|v| v.as_str())
            .and_then(ThemeNavigationLogo::from_str_option);
        if s != NavigationModeSettings::default() {
            out.navigation = Some(s);
        }
    }
    if let Some(sec) = obj.get("library").and_then(|v| v.as_object()) {
        let mut s = LibraryModeSettings::default();
        s.density = sec
            .get("density")
            .and_then(|v| v.as_str())
            .and_then(ThemeLibraryDensity::from_str_option);
        s.selection = sec
            .get("selection")
            .and_then(|v| v.as_str())
            .and_then(ThemeLibrarySelection::from_str_option);
        s.title_overlay = sec
            .get("titleOverlay")
            .and_then(|v| v.as_str())
            .and_then(ThemeLibraryTitleOverlay::from_str_option);
        if s != LibraryModeSettings::default() {
            out.library = Some(s);
        }
    }
    if let Some(sec) = obj.get("player").and_then(|v| v.as_object()) {
        let mut s = PlayerModeSettings::default();
        s.layout = sec
            .get("layout")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerLayout::from_str_option);
        s.backdrop = sec
            .get("backdrop")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerBackdrop::from_str_option);
        s.controls = sec
            .get("controls")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerControls::from_str_option);
        s.title_align = sec
            .get("titleAlign")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerTitleAlign::from_str_option);
        s.lyrics_align = sec
            .get("lyricsAlign")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerLyricsAlign::from_str_option);
        s.lyric_highlight = sec
            .get("lyricHighlight")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerLyricHighlight::from_str_option);
        s.time_style = sec
            .get("timeStyle")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerTimeStyle::from_str_option);
        s.stage_align = sec
            .get("stageAlign")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerStageAlign::from_str_option);
        s.progress = sec
            .get("progress")
            .and_then(|v| v.as_str())
            .and_then(ThemePlayerProgressStyle::from_str_option);
        if s != PlayerModeSettings::default() {
            out.player = Some(s);
        }
    }
    if let Some(sec) = obj.get("artwork").and_then(|v| v.as_object()) {
        let mut s = ArtworkModeSettings::default();
        s.frame = sec
            .get("frame")
            .and_then(|v| v.as_str())
            .and_then(ThemeArtworkFrame::from_str_option);
        s.spin = sec
            .get("spin")
            .and_then(|v| v.as_str())
            .and_then(ThemeArtworkSpin::from_str_option);
        s.transition = sec
            .get("transition")
            .and_then(|v| v.as_str())
            .and_then(ThemeArtworkTransition::from_str_option);
        s.shadow = sec
            .get("shadow")
            .and_then(|v| v.as_str())
            .and_then(ThemeArtworkShadow::from_str_option);
        if s != ArtworkModeSettings::default() {
            out.artwork = Some(s);
        }
    }
    if let Some(sec) = obj.get("equalizer").and_then(|v| v.as_object()) {
        let mut s = EqualizerModeSettings::default();
        s.panel = sec
            .get("panel")
            .and_then(|v| v.as_str())
            .and_then(ThemeEqualizerPanelStyle::from_str_option);
        s.slider = sec
            .get("slider")
            .and_then(|v| v.as_str())
            .and_then(ThemeEqualizerSliderStyle::from_str_option);
        s.knob = sec
            .get("knob")
            .and_then(|v| v.as_str())
            .and_then(ThemeEqualizerKnobIndicator::from_str_option);
        s.spectrum = sec
            .get("spectrum")
            .and_then(|v| v.as_str())
            .and_then(ThemeEqualizerSpectrumStyle::from_str_option);
        s.button = sec
            .get("button")
            .and_then(|v| v.as_str())
            .and_then(ThemeEqualizerButtonStyle::from_str_option);
        if s != EqualizerModeSettings::default() {
            out.equalizer = Some(s);
        }
    }
    if let Some(sec) = obj.get("icons").and_then(|v| v.as_object()) {
        if let Some(family) = sec
            .get("family")
            .and_then(|v| v.as_str())
            .and_then(ThemeIconFamily::from_str_option)
        {
            out.icons = Some(IconModeSettings {
                family: Some(family),
            });
        }
    }
    if let Some(sec) = obj.get("typography").and_then(|v| v.as_object()) {
        let mut s = TypographyModeSettings::default();
        s.title_case = sec
            .get("titleCase")
            .and_then(|v| v.as_str())
            .and_then(ThemeTitleCase::from_str_option);
        s.lyric_accent = sec
            .get("lyricAccent")
            .and_then(|v| v.as_str())
            .and_then(ThemeLyricAccent::from_str_option);
        s.title_color = sec
            .get("titleColor")
            .and_then(|v| v.as_str())
            .and_then(ThemeTitleColorStyle::from_str_option);
        if s != TypographyModeSettings::default() {
            out.typography = Some(s);
        }
    }
    if let Some(sec) = obj.get("visibility").and_then(|v| v.as_object()) {
        let mut vis = IndexMap::new();
        for &slot in THEME_VISIBILITY_SLOT_IDS {
            if let Some(b) = sec.get(slot.as_str()).and_then(|v| v.as_bool()) {
                vis.insert(slot, b);
            }
        }
        if !vis.is_empty() {
            out.visibility = Some(vis);
        }
    }

    out
}

/// Resolves complete `ThemeModes` by layering `base` and `overrides` on top of `default_theme_modes()`.
pub fn resolve_theme_modes(
    overrides: Option<&ThemeModes>,
    base: Option<&ThemeModes>,
) -> ThemeModes {
    let def = default_theme_modes();
    let d_app = def.appearance.unwrap_or_default();
    let b_app = base.and_then(|m| m.appearance.as_ref());
    let o_app = overrides.and_then(|m| m.appearance.as_ref());

    let d_nav = def.navigation.unwrap_or_default();
    let b_nav = base.and_then(|m| m.navigation.as_ref());
    let o_nav = overrides.and_then(|m| m.navigation.as_ref());

    let d_lib = def.library.unwrap_or_default();
    let b_lib = base.and_then(|m| m.library.as_ref());
    let o_lib = overrides.and_then(|m| m.library.as_ref());

    let d_ply = def.player.unwrap_or_default();
    let b_ply = base.and_then(|m| m.player.as_ref());
    let o_ply = overrides.and_then(|m| m.player.as_ref());

    let d_art = def.artwork.unwrap_or_default();
    let b_art = base.and_then(|m| m.artwork.as_ref());
    let o_art = overrides.and_then(|m| m.artwork.as_ref());

    let d_eq = def.equalizer.unwrap_or_default();
    let b_eq = base.and_then(|m| m.equalizer.as_ref());
    let o_eq = overrides.and_then(|m| m.equalizer.as_ref());

    let d_ico = def.icons.unwrap_or_default();
    let b_ico = base.and_then(|m| m.icons.as_ref());
    let o_ico = overrides.and_then(|m| m.icons.as_ref());

    let d_typ = def.typography.unwrap_or_default();
    let b_typ = base.and_then(|m| m.typography.as_ref());
    let o_typ = overrides.and_then(|m| m.typography.as_ref());

    let mut vis = def.visibility.unwrap_or_default();
    if let Some(bv) = base.and_then(|m| m.visibility.as_ref()) {
        for (k, v) in bv {
            vis.insert(*k, *v);
        }
    }
    if let Some(ov) = overrides.and_then(|m| m.visibility.as_ref()) {
        for (k, v) in ov {
            vis.insert(*k, *v);
        }
    }

    ThemeModes {
        appearance: Some(AppearanceModeSettings {
            accent_source: o_app
                .and_then(|x| x.accent_source)
                .or_else(|| b_app.and_then(|x| x.accent_source))
                .or(d_app.accent_source),
            background_treatment: o_app
                .and_then(|x| x.background_treatment)
                .or_else(|| b_app.and_then(|x| x.background_treatment))
                .or(d_app.background_treatment),
            tone_scheduling: o_app
                .and_then(|x| x.tone_scheduling)
                .or_else(|| b_app.and_then(|x| x.tone_scheduling))
                .or(d_app.tone_scheduling),
            contrast_guard: o_app
                .and_then(|x| x.contrast_guard)
                .or_else(|| b_app.and_then(|x| x.contrast_guard))
                .or(d_app.contrast_guard),
            effects_mode: o_app
                .and_then(|x| x.effects_mode)
                .or_else(|| b_app.and_then(|x| x.effects_mode))
                .or(d_app.effects_mode),
        }),
        navigation: Some(NavigationModeSettings {
            style: o_nav
                .and_then(|x| x.style)
                .or_else(|| b_nav.and_then(|x| x.style))
                .or(d_nav.style),
            icon_scale: o_nav
                .and_then(|x| x.icon_scale)
                .or_else(|| b_nav.and_then(|x| x.icon_scale))
                .or(d_nav.icon_scale),
            logo: o_nav
                .and_then(|x| x.logo)
                .or_else(|| b_nav.and_then(|x| x.logo))
                .or(d_nav.logo),
        }),
        library: Some(LibraryModeSettings {
            density: o_lib
                .and_then(|x| x.density)
                .or_else(|| b_lib.and_then(|x| x.density))
                .or(d_lib.density),
            selection: o_lib
                .and_then(|x| x.selection)
                .or_else(|| b_lib.and_then(|x| x.selection))
                .or(d_lib.selection),
            title_overlay: o_lib
                .and_then(|x| x.title_overlay)
                .or_else(|| b_lib.and_then(|x| x.title_overlay))
                .or(d_lib.title_overlay),
        }),
        player: Some(PlayerModeSettings {
            layout: o_ply
                .and_then(|x| x.layout)
                .or_else(|| b_ply.and_then(|x| x.layout))
                .or(d_ply.layout),
            backdrop: o_ply
                .and_then(|x| x.backdrop)
                .or_else(|| b_ply.and_then(|x| x.backdrop))
                .or(d_ply.backdrop),
            controls: o_ply
                .and_then(|x| x.controls)
                .or_else(|| b_ply.and_then(|x| x.controls))
                .or(d_ply.controls),
            title_align: o_ply
                .and_then(|x| x.title_align)
                .or_else(|| b_ply.and_then(|x| x.title_align))
                .or(d_ply.title_align),
            lyrics_align: o_ply
                .and_then(|x| x.lyrics_align)
                .or_else(|| b_ply.and_then(|x| x.lyrics_align))
                .or(d_ply.lyrics_align),
            lyric_highlight: o_ply
                .and_then(|x| x.lyric_highlight)
                .or_else(|| b_ply.and_then(|x| x.lyric_highlight))
                .or(d_ply.lyric_highlight),
            time_style: o_ply
                .and_then(|x| x.time_style)
                .or_else(|| b_ply.and_then(|x| x.time_style))
                .or(d_ply.time_style),
            stage_align: o_ply
                .and_then(|x| x.stage_align)
                .or_else(|| b_ply.and_then(|x| x.stage_align))
                .or(d_ply.stage_align),
            progress: o_ply
                .and_then(|x| x.progress)
                .or_else(|| b_ply.and_then(|x| x.progress))
                .or(d_ply.progress),
        }),
        artwork: Some(ArtworkModeSettings {
            frame: o_art
                .and_then(|x| x.frame)
                .or_else(|| b_art.and_then(|x| x.frame))
                .or(d_art.frame),
            spin: o_art
                .and_then(|x| x.spin)
                .or_else(|| b_art.and_then(|x| x.spin))
                .or(d_art.spin),
            transition: o_art
                .and_then(|x| x.transition)
                .or_else(|| b_art.and_then(|x| x.transition))
                .or(d_art.transition),
            shadow: o_art
                .and_then(|x| x.shadow)
                .or_else(|| b_art.and_then(|x| x.shadow))
                .or(d_art.shadow),
        }),
        equalizer: Some(EqualizerModeSettings {
            panel: o_eq
                .and_then(|x| x.panel)
                .or_else(|| b_eq.and_then(|x| x.panel))
                .or(d_eq.panel),
            slider: o_eq
                .and_then(|x| x.slider)
                .or_else(|| b_eq.and_then(|x| x.slider))
                .or(d_eq.slider),
            knob: o_eq
                .and_then(|x| x.knob)
                .or_else(|| b_eq.and_then(|x| x.knob))
                .or(d_eq.knob),
            spectrum: o_eq
                .and_then(|x| x.spectrum)
                .or_else(|| b_eq.and_then(|x| x.spectrum))
                .or(d_eq.spectrum),
            button: o_eq
                .and_then(|x| x.button)
                .or_else(|| b_eq.and_then(|x| x.button))
                .or(d_eq.button),
        }),
        icons: Some(IconModeSettings {
            family: o_ico
                .and_then(|x| x.family)
                .or_else(|| b_ico.and_then(|x| x.family))
                .or(d_ico.family),
        }),
        typography: Some(TypographyModeSettings {
            title_case: o_typ
                .and_then(|x| x.title_case)
                .or_else(|| b_typ.and_then(|x| x.title_case))
                .or(d_typ.title_case),
            lyric_accent: o_typ
                .and_then(|x| x.lyric_accent)
                .or_else(|| b_typ.and_then(|x| x.lyric_accent))
                .or(d_typ.lyric_accent),
            title_color: o_typ
                .and_then(|x| x.title_color)
                .or_else(|| b_typ.and_then(|x| x.title_color))
                .or(d_typ.title_color),
        }),
        visibility: Some(vis),
    }
}

/// Converts resolved or partial `ThemeModes` into `data-te-*` attribute key/value pairs.
pub fn theme_modes_to_data_attributes(modes: &ThemeModes) -> IndexMap<String, String> {
    let mut attrs = IndexMap::new();
    let mut push = |id: &str, val: Option<&str>| {
        if let Some(v) = val {
            if let Some(def) = THEME_MODE_DEFINITIONS.iter().find(|d| d.id == id) {
                attrs.insert(def.data_attribute.to_string(), v.to_string());
            }
        }
    };
    if let Some(a) = &modes.appearance {
        push(
            "appearance.accentSource",
            a.accent_source.map(ThemeAppearanceAccentSource::as_str),
        );
        push(
            "appearance.backgroundTreatment",
            a.background_treatment.map(ThemeBackgroundTreatment::as_str),
        );
        push(
            "appearance.toneScheduling",
            a.tone_scheduling.map(ThemeToneScheduling::as_str),
        );
        push(
            "appearance.contrastGuard",
            a.contrast_guard.map(ContrastGuardMode::as_str),
        );
        push(
            "appearance.effectsMode",
            a.effects_mode.map(ThemeEffectsMode::as_str),
        );
    }
    if let Some(n) = &modes.navigation {
        push(
            "navigation.style",
            n.style.map(ThemeNavigationStyle::as_str),
        );
        push(
            "navigation.iconScale",
            n.icon_scale.map(ThemeIconScale::as_str),
        );
        push("navigation.logo", n.logo.map(ThemeNavigationLogo::as_str));
    }
    if let Some(l) = &modes.library {
        push(
            "library.density",
            l.density.map(ThemeLibraryDensity::as_str),
        );
        push(
            "library.selection",
            l.selection.map(ThemeLibrarySelection::as_str),
        );
        push(
            "library.titleOverlay",
            l.title_overlay.map(ThemeLibraryTitleOverlay::as_str),
        );
    }
    if let Some(p) = &modes.player {
        push("player.layout", p.layout.map(ThemePlayerLayout::as_str));
        push(
            "player.backdrop",
            p.backdrop.map(ThemePlayerBackdrop::as_str),
        );
        push(
            "player.controls",
            p.controls.map(ThemePlayerControls::as_str),
        );
        push(
            "player.titleAlign",
            p.title_align.map(ThemePlayerTitleAlign::as_str),
        );
        push(
            "player.lyricsAlign",
            p.lyrics_align.map(ThemePlayerLyricsAlign::as_str),
        );
        push(
            "player.lyricHighlight",
            p.lyric_highlight.map(ThemePlayerLyricHighlight::as_str),
        );
        push(
            "player.timeStyle",
            p.time_style.map(ThemePlayerTimeStyle::as_str),
        );
        push(
            "player.stageAlign",
            p.stage_align.map(ThemePlayerStageAlign::as_str),
        );
        push(
            "player.progress",
            p.progress.map(ThemePlayerProgressStyle::as_str),
        );
    }
    if let Some(art) = &modes.artwork {
        push("artwork.frame", art.frame.map(ThemeArtworkFrame::as_str));
        push("artwork.spin", art.spin.map(ThemeArtworkSpin::as_str));
        push(
            "artwork.transition",
            art.transition.map(ThemeArtworkTransition::as_str),
        );
        push("artwork.shadow", art.shadow.map(ThemeArtworkShadow::as_str));
    }
    if let Some(eq) = &modes.equalizer {
        push(
            "equalizer.panel",
            eq.panel.map(ThemeEqualizerPanelStyle::as_str),
        );
        push(
            "equalizer.slider",
            eq.slider.map(ThemeEqualizerSliderStyle::as_str),
        );
        push(
            "equalizer.knob",
            eq.knob.map(ThemeEqualizerKnobIndicator::as_str),
        );
        push(
            "equalizer.spectrum",
            eq.spectrum.map(ThemeEqualizerSpectrumStyle::as_str),
        );
        push(
            "equalizer.button",
            eq.button.map(ThemeEqualizerButtonStyle::as_str),
        );
    }
    if let Some(ico) = &modes.icons {
        push("icons.family", ico.family.map(ThemeIconFamily::as_str));
    }
    if let Some(typ) = &modes.typography {
        push(
            "typography.titleCase",
            typ.title_case.map(ThemeTitleCase::as_str),
        );
        push(
            "typography.lyricAccent",
            typ.lyric_accent.map(ThemeLyricAccent::as_str),
        );
        push(
            "typography.titleColor",
            typ.title_color.map(ThemeTitleColorStyle::as_str),
        );
    }
    if let Some(vis) = &modes.visibility {
        for &slot in THEME_VISIBILITY_SLOT_IDS {
            if let Some(&b) = vis.get(&slot) {
                attrs.insert(
                    slot.data_attribute().to_string(),
                    if b { "true" } else { "false" }.to_string(),
                );
            }
        }
    }
    attrs
}

/// Identifies unsupported domains, mode IDs, or option values in raw JSON `modes`,
/// capped at 64 entries (`findUnsupportedThemeModeIds` in `src/shared/theme.ts`).
pub fn find_unsupported_theme_mode_ids(value: &serde_json::Value) -> Vec<String> {
    let Some(obj) = value.as_object() else {
        return Vec::new();
    };
    let supported_domains: BTreeSet<&'static str> = THEME_MODE_DEFINITIONS
        .iter()
        .filter_map(|def| def.id.split('.').next())
        .collect();
    let mut unsupported = IndexMap::<String, ()>::new();

    for (domain, section) in obj {
        if domain == "visibility" {
            let Some(sec_obj) = section.as_object() else {
                unsupported.insert(domain.clone(), ());
                continue;
            };
            for (id, visible) in sec_obj {
                if ThemeVisibilitySlotId::from_str_id(id).is_none() || !visible.is_boolean() {
                    unsupported.insert(format!("{domain}.{id}"), ());
                }
            }
            continue;
        }
        if !supported_domains.contains(domain.as_str()) {
            unsupported.insert(domain.clone(), ());
            continue;
        }
        let Some(sec_obj) = section.as_object() else {
            unsupported.insert(domain.clone(), ());
            continue;
        };
        for (key, mode_val) in sec_obj {
            let id = format!("{domain}.{key}");
            let def = THEME_MODE_DEFINITIONS.iter().find(|d| d.id == id);
            let valid = def
                .and_then(|d| mode_val.as_str().map(|s| d.options.contains(&s)))
                .unwrap_or(false);
            if !valid {
                unsupported.insert(id, ());
            }
        }
    }
    unsupported.into_keys().take(64).collect()
}

// ---------------------------------------------------------------------------
// 62 Theme Icon Slots (`THEME_ICON_SLOT_REGISTRY`)
// ---------------------------------------------------------------------------

/// UI domain owning an icon slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeIconDomain {
    Navigation,
    Library,
    Playback,
}

/// Metadata for a single icon slot in `THEME_ICON_SLOT_REGISTRY`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeIconSlotInfo {
    /// Canonical dot-separated slot key (`navigation.home`, etc.).
    pub id: &'static str,
    /// Enumerated slot variant.
    pub slot: ThemeIconSlot,
    /// Owning domain.
    pub domain: ThemeIconDomain,
    /// Phosphor glyph name without prefix (e.g. `"house"`).
    pub phosphor_glyph: &'static str,
    /// Human-readable Chinese label.
    pub label: &'static str,
}

impl ThemeIconSlotInfo {
    /// Resolves the Phosphor CSS class list for `family` (`ph ph-*`, `ph-bold ph-*`, `ph-fill ph-*`).
    pub fn class_for_family(&self, family: ThemeIconFamily) -> String {
        match family {
            ThemeIconFamily::Outline => format!("ph ph-{}", self.phosphor_glyph),
            ThemeIconFamily::Rounded => format!("ph-bold ph-{}", self.phosphor_glyph),
            ThemeIconFamily::Filled => format!("ph-fill ph-{}", self.phosphor_glyph),
        }
    }
}

/// All 62 canonical icon slots from `THEME_ICON_SLOT_REGISTRY` (`src/shared/theme.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ThemeIconSlot {
    #[serde(rename = "navigation.home")]
    NavigationHome,
    #[serde(rename = "navigation.songs")]
    NavigationSongs,
    #[serde(rename = "navigation.artists")]
    NavigationArtists,
    #[serde(rename = "navigation.albums")]
    NavigationAlbums,
    #[serde(rename = "navigation.genres")]
    NavigationGenres,
    #[serde(rename = "navigation.playlists")]
    NavigationPlaylists,
    #[serde(rename = "navigation.folders")]
    NavigationFolders,
    #[serde(rename = "navigation.recent")]
    NavigationRecent,
    #[serde(rename = "navigation.refresh")]
    NavigationRefresh,
    #[serde(rename = "navigation.analytics")]
    NavigationAnalytics,
    #[serde(rename = "navigation.streaming")]
    NavigationStreaming,
    #[serde(rename = "navigation.radio")]
    NavigationRadio,
    #[serde(rename = "navigation.import")]
    NavigationImport,
    #[serde(rename = "navigation.plugin")]
    NavigationPlugin,
    #[serde(rename = "navigation.menu")]
    NavigationMenu,
    #[serde(rename = "navigation.back")]
    NavigationBack,
    #[serde(rename = "navigation.settings")]
    NavigationSettings,
    #[serde(rename = "navigation.appearance")]
    NavigationAppearance,
    #[serde(rename = "navigation.day")]
    NavigationDay,
    #[serde(rename = "navigation.night")]
    NavigationNight,
    #[serde(rename = "navigation.layers")]
    NavigationLayers,
    #[serde(rename = "navigation.camera")]
    NavigationCamera,
    #[serde(rename = "navigation.person")]
    NavigationPerson,
    #[serde(rename = "navigation.notification")]
    NavigationNotification,
    #[serde(rename = "navigation.quiet")]
    NavigationQuiet,
    #[serde(rename = "navigation.search")]
    NavigationSearch,
    #[serde(rename = "navigation.favorite")]
    NavigationFavorite,
    #[serde(rename = "navigation.cloud")]
    NavigationCloud,
    #[serde(rename = "navigation.network")]
    NavigationNetwork,
    #[serde(rename = "navigation.zones")]
    NavigationZones,
    #[serde(rename = "navigation.expand")]
    NavigationExpand,
    #[serde(rename = "navigation.collapse")]
    NavigationCollapse,
    #[serde(rename = "library.search")]
    LibrarySearch,
    #[serde(rename = "library.clear")]
    LibraryClear,
    #[serde(rename = "library.artist")]
    LibraryArtist,
    #[serde(rename = "library.album")]
    LibraryAlbum,
    #[serde(rename = "library.genre")]
    LibraryGenre,
    #[serde(rename = "library.playlist")]
    LibraryPlaylist,
    #[serde(rename = "library.folder")]
    LibraryFolder,
    #[serde(rename = "library.add")]
    LibraryAdd,
    #[serde(rename = "library.play")]
    LibraryPlay,
    #[serde(rename = "library.shuffle")]
    LibraryShuffle,
    #[serde(rename = "library.empty")]
    LibraryEmpty,
    #[serde(rename = "library.selected")]
    LibrarySelected,
    #[serde(rename = "library.playing")]
    LibraryPlaying,
    #[serde(rename = "library.filter")]
    LibraryFilter,
    #[serde(rename = "playback.play")]
    PlaybackPlay,
    #[serde(rename = "playback.pause")]
    PlaybackPause,
    #[serde(rename = "playback.previous")]
    PlaybackPrevious,
    #[serde(rename = "playback.next")]
    PlaybackNext,
    #[serde(rename = "playback.volume")]
    PlaybackVolume,
    #[serde(rename = "playback.muted")]
    PlaybackMuted,
    #[serde(rename = "playback.queue")]
    PlaybackQueue,
    #[serde(rename = "playback.equalizer")]
    PlaybackEqualizer,
    #[serde(rename = "playback.miniPlayer")]
    PlaybackMiniPlayer,
    #[serde(rename = "playback.favorite")]
    PlaybackFavorite,
    #[serde(rename = "playback.favoriteActive")]
    PlaybackFavoriteActive,
    #[serde(rename = "playback.sequential")]
    PlaybackSequential,
    #[serde(rename = "playback.listLoop")]
    PlaybackListLoop,
    #[serde(rename = "playback.repeat")]
    PlaybackRepeat,
    #[serde(rename = "playback.shuffle")]
    PlaybackShuffle,
    #[serde(rename = "playback.heart")]
    PlaybackHeart,
}

impl ThemeIconSlot {
    /// Returns the dot-separated slot identifier string.
    pub const fn as_str(self) -> &'static str {
        self.info().id
    }

    /// Returns static metadata (domain, Phosphor glyph, label) for this slot.
    pub const fn info(self) -> &'static ThemeIconSlotInfo {
        &THEME_ICON_SLOT_REGISTRY[self as usize]
    }

    /// Resolves a string slot name (e.g. `"navigation.home"`) to `ThemeIconSlot`.
    pub fn from_str_id(id: &str) -> Option<Self> {
        THEME_ICON_SLOT_REGISTRY
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.slot)
    }
}

/// Complete registry of all 62 icon slots (`32` navigation + `14` library + `16` playback).
pub const THEME_ICON_SLOT_REGISTRY: &[ThemeIconSlotInfo] = &[
    ThemeIconSlotInfo {
        id: "navigation.home",
        slot: ThemeIconSlot::NavigationHome,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "house",
        label: "首页",
    },
    ThemeIconSlotInfo {
        id: "navigation.songs",
        slot: ThemeIconSlot::NavigationSongs,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "music-notes-simple",
        label: "歌曲",
    },
    ThemeIconSlotInfo {
        id: "navigation.artists",
        slot: ThemeIconSlot::NavigationArtists,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "microphone-stage",
        label: "歌手",
    },
    ThemeIconSlotInfo {
        id: "navigation.albums",
        slot: ThemeIconSlot::NavigationAlbums,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "disc",
        label: "专辑",
    },
    ThemeIconSlotInfo {
        id: "navigation.genres",
        slot: ThemeIconSlot::NavigationGenres,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "tag",
        label: "曲风",
    },
    ThemeIconSlotInfo {
        id: "navigation.playlists",
        slot: ThemeIconSlot::NavigationPlaylists,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "playlist",
        label: "歌单",
    },
    ThemeIconSlotInfo {
        id: "navigation.folders",
        slot: ThemeIconSlot::NavigationFolders,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "folder-open",
        label: "文件夹",
    },
    ThemeIconSlotInfo {
        id: "navigation.recent",
        slot: ThemeIconSlot::NavigationRecent,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "clock-counter-clockwise",
        label: "最近播放",
    },
    ThemeIconSlotInfo {
        id: "navigation.refresh",
        slot: ThemeIconSlot::NavigationRefresh,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "arrows-clockwise",
        label: "刷新资料库",
    },
    ThemeIconSlotInfo {
        id: "navigation.analytics",
        slot: ThemeIconSlot::NavigationAnalytics,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "chart-bar",
        label: "聆听统计",
    },
    ThemeIconSlotInfo {
        id: "navigation.streaming",
        slot: ThemeIconSlot::NavigationStreaming,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "globe",
        label: "流媒体",
    },
    ThemeIconSlotInfo {
        id: "navigation.radio",
        slot: ThemeIconSlot::NavigationRadio,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "radio",
        label: "电台",
    },
    ThemeIconSlotInfo {
        id: "navigation.import",
        slot: ThemeIconSlot::NavigationImport,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "plus",
        label: "导入音乐",
    },
    ThemeIconSlotInfo {
        id: "navigation.plugin",
        slot: ThemeIconSlot::NavigationPlugin,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "puzzle-piece",
        label: "插件",
    },
    ThemeIconSlotInfo {
        id: "navigation.menu",
        slot: ThemeIconSlot::NavigationMenu,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "list",
        label: "导航菜单",
    },
    ThemeIconSlotInfo {
        id: "navigation.back",
        slot: ThemeIconSlot::NavigationBack,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "arrow-left",
        label: "返回",
    },
    ThemeIconSlotInfo {
        id: "navigation.settings",
        slot: ThemeIconSlot::NavigationSettings,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "gear-six",
        label: "设置",
    },
    ThemeIconSlotInfo {
        id: "navigation.appearance",
        slot: ThemeIconSlot::NavigationAppearance,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "t-shirt",
        label: "外观",
    },
    ThemeIconSlotInfo {
        id: "navigation.day",
        slot: ThemeIconSlot::NavigationDay,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "sun",
        label: "浅色外观",
    },
    ThemeIconSlotInfo {
        id: "navigation.night",
        slot: ThemeIconSlot::NavigationNight,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "moon",
        label: "深色外观",
    },
    ThemeIconSlotInfo {
        id: "navigation.layers",
        slot: ThemeIconSlot::NavigationLayers,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "cube",
        label: "图层",
    },
    ThemeIconSlotInfo {
        id: "navigation.camera",
        slot: ThemeIconSlot::NavigationCamera,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "camera",
        label: "快照",
    },
    ThemeIconSlotInfo {
        id: "navigation.person",
        slot: ThemeIconSlot::NavigationPerson,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "user-circle",
        label: "账户",
    },
    ThemeIconSlotInfo {
        id: "navigation.notification",
        slot: ThemeIconSlot::NavigationNotification,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "bell",
        label: "通知",
    },
    ThemeIconSlotInfo {
        id: "navigation.quiet",
        slot: ThemeIconSlot::NavigationQuiet,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "bell-slash",
        label: "静音通知",
    },
    ThemeIconSlotInfo {
        id: "navigation.search",
        slot: ThemeIconSlot::NavigationSearch,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "magnifying-glass",
        label: "搜索",
    },
    ThemeIconSlotInfo {
        id: "navigation.favorite",
        slot: ThemeIconSlot::NavigationFavorite,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "heart",
        label: "收藏入口",
    },
    ThemeIconSlotInfo {
        id: "navigation.cloud",
        slot: ThemeIconSlot::NavigationCloud,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "cloud",
        label: "云盘",
    },
    ThemeIconSlotInfo {
        id: "navigation.network",
        slot: ThemeIconSlot::NavigationNetwork,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "hard-drives",
        label: "网络来源",
    },
    ThemeIconSlotInfo {
        id: "navigation.zones",
        slot: ThemeIconSlot::NavigationZones,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "speaker-hifi",
        label: "声区",
    },
    ThemeIconSlotInfo {
        id: "navigation.expand",
        slot: ThemeIconSlot::NavigationExpand,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "caret-right",
        label: "展开",
    },
    ThemeIconSlotInfo {
        id: "navigation.collapse",
        slot: ThemeIconSlot::NavigationCollapse,
        domain: ThemeIconDomain::Navigation,
        phosphor_glyph: "caret-down",
        label: "折叠",
    },
    ThemeIconSlotInfo {
        id: "library.search",
        slot: ThemeIconSlot::LibrarySearch,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "magnifying-glass",
        label: "搜索资料库",
    },
    ThemeIconSlotInfo {
        id: "library.clear",
        slot: ThemeIconSlot::LibraryClear,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "x",
        label: "清除搜索",
    },
    ThemeIconSlotInfo {
        id: "library.artist",
        slot: ThemeIconSlot::LibraryArtist,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "microphone-stage",
        label: "歌手集合",
    },
    ThemeIconSlotInfo {
        id: "library.album",
        slot: ThemeIconSlot::LibraryAlbum,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "disc",
        label: "专辑集合",
    },
    ThemeIconSlotInfo {
        id: "library.genre",
        slot: ThemeIconSlot::LibraryGenre,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "tag",
        label: "曲风集合",
    },
    ThemeIconSlotInfo {
        id: "library.playlist",
        slot: ThemeIconSlot::LibraryPlaylist,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "playlist",
        label: "歌单集合",
    },
    ThemeIconSlotInfo {
        id: "library.folder",
        slot: ThemeIconSlot::LibraryFolder,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "folder-open",
        label: "文件夹集合",
    },
    ThemeIconSlotInfo {
        id: "library.add",
        slot: ThemeIconSlot::LibraryAdd,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "plus",
        label: "新建集合",
    },
    ThemeIconSlotInfo {
        id: "library.play",
        slot: ThemeIconSlot::LibraryPlay,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "play",
        label: "播放集合",
    },
    ThemeIconSlotInfo {
        id: "library.shuffle",
        slot: ThemeIconSlot::LibraryShuffle,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "shuffle",
        label: "随机播放集合",
    },
    ThemeIconSlotInfo {
        id: "library.empty",
        slot: ThemeIconSlot::LibraryEmpty,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "waveform",
        label: "资料库空状态",
    },
    ThemeIconSlotInfo {
        id: "library.selected",
        slot: ThemeIconSlot::LibrarySelected,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "check",
        label: "已选中",
    },
    ThemeIconSlotInfo {
        id: "library.playing",
        slot: ThemeIconSlot::LibraryPlaying,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "speaker-high",
        label: "正在播放",
    },
    ThemeIconSlotInfo {
        id: "library.filter",
        slot: ThemeIconSlot::LibraryFilter,
        domain: ThemeIconDomain::Library,
        phosphor_glyph: "funnel",
        label: "筛选资料库",
    },
    ThemeIconSlotInfo {
        id: "playback.play",
        slot: ThemeIconSlot::PlaybackPlay,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "play",
        label: "播放",
    },
    ThemeIconSlotInfo {
        id: "playback.pause",
        slot: ThemeIconSlot::PlaybackPause,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "pause",
        label: "暂停",
    },
    ThemeIconSlotInfo {
        id: "playback.previous",
        slot: ThemeIconSlot::PlaybackPrevious,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "skip-back",
        label: "上一首",
    },
    ThemeIconSlotInfo {
        id: "playback.next",
        slot: ThemeIconSlot::PlaybackNext,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "skip-forward",
        label: "下一首",
    },
    ThemeIconSlotInfo {
        id: "playback.volume",
        slot: ThemeIconSlot::PlaybackVolume,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "speaker-high",
        label: "音量",
    },
    ThemeIconSlotInfo {
        id: "playback.muted",
        slot: ThemeIconSlot::PlaybackMuted,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "speaker-x",
        label: "静音",
    },
    ThemeIconSlotInfo {
        id: "playback.queue",
        slot: ThemeIconSlot::PlaybackQueue,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "queue",
        label: "播放队列",
    },
    ThemeIconSlotInfo {
        id: "playback.equalizer",
        slot: ThemeIconSlot::PlaybackEqualizer,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "sliders",
        label: "音频调节",
    },
    ThemeIconSlotInfo {
        id: "playback.miniPlayer",
        slot: ThemeIconSlot::PlaybackMiniPlayer,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "picture-in-picture",
        label: "迷你播放器",
    },
    ThemeIconSlotInfo {
        id: "playback.favorite",
        slot: ThemeIconSlot::PlaybackFavorite,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "heart",
        label: "未收藏",
    },
    ThemeIconSlotInfo {
        id: "playback.favoriteActive",
        slot: ThemeIconSlot::PlaybackFavoriteActive,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "heart",
        label: "已收藏",
    },
    ThemeIconSlotInfo {
        id: "playback.sequential",
        slot: ThemeIconSlot::PlaybackSequential,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "arrow-right",
        label: "顺序播放",
    },
    ThemeIconSlotInfo {
        id: "playback.listLoop",
        slot: ThemeIconSlot::PlaybackListLoop,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "repeat",
        label: "列表循环",
    },
    ThemeIconSlotInfo {
        id: "playback.repeat",
        slot: ThemeIconSlot::PlaybackRepeat,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "repeat-once",
        label: "单曲循环",
    },
    ThemeIconSlotInfo {
        id: "playback.shuffle",
        slot: ThemeIconSlot::PlaybackShuffle,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "shuffle",
        label: "随机播放",
    },
    ThemeIconSlotInfo {
        id: "playback.heart",
        slot: ThemeIconSlot::PlaybackHeart,
        domain: ThemeIconDomain::Playback,
        phosphor_glyph: "heart-half",
        label: "心动模式",
    },
];

/// Resolves the Phosphor class list for a slot and icon family.
pub fn resolve_theme_icon_classes(slot: ThemeIconSlot, family: ThemeIconFamily) -> String {
    slot.info().class_for_family(family)
}

// ---------------------------------------------------------------------------
// Time-of-day tone schedule (`ThemeToneSchedule`)
// ---------------------------------------------------------------------------

/// Time-of-day schedule switching between `pureWhite` and `dark` tones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeToneSchedule {
    /// Minutes since midnight (`0..1440`) when light tone begins (`07:00 = 420`).
    pub light_start_minutes: u16,
    /// Minutes since midnight (`0..1440`) when dark tone begins (`19:00 = 1140`).
    pub dark_start_minutes: u16,
}

impl Default for ThemeToneSchedule {
    fn default() -> Self {
        DEFAULT_THEME_TONE_SCHEDULE
    }
}

/// Default 07:00 light / 19:00 dark schedule.
pub const DEFAULT_THEME_TONE_SCHEDULE: ThemeToneSchedule = ThemeToneSchedule {
    light_start_minutes: 7 * 60,
    dark_start_minutes: 19 * 60,
};

/// Validates a `ThemeToneSchedule` (both endpoints in `0..1440` and not equal).
pub fn normalize_theme_tone_schedule(schedule: ThemeToneSchedule) -> Option<ThemeToneSchedule> {
    if schedule.light_start_minutes >= 24 * 60
        || schedule.dark_start_minutes >= 24 * 60
        || schedule.light_start_minutes == schedule.dark_start_minutes
    {
        return None;
    }
    Some(schedule)
}

/// Resolves the scheduled tone at local wall-clock `(hour, minute)`.
pub fn resolve_scheduled_theme_tone(
    hour: u8,
    minute: u8,
    schedule: Option<ThemeToneSchedule>,
) -> ThemeTone {
    let normalized = schedule
        .and_then(normalize_theme_tone_schedule)
        .unwrap_or(DEFAULT_THEME_TONE_SCHEDULE);
    let minutes = u16::from(hour) * 60 + u16::from(minute);
    let is_light = if normalized.light_start_minutes < normalized.dark_start_minutes {
        minutes >= normalized.light_start_minutes && minutes < normalized.dark_start_minutes
    } else {
        minutes >= normalized.light_start_minutes || minutes < normalized.dark_start_minutes
    };
    if is_light {
        ThemeTone::PureWhite
    } else {
        ThemeTone::Dark
    }
}
