//! Nova look: the user-tunable print language of the Nova edition.
//!
//! The classic Theme Workshop rewrites CSS tokens for the classic shell. Nova pages
//! instead draw with a small paper/ink/accent kit, halftone dots, two typefaces and a
//! handful of radii. A [`NovaLook`] carries every knob of that kit. Its default value
//! reproduces the stock Nova look exactly, so an untouched setting changes nothing.

use serde::{Deserialize, Serialize};

/// Where the Nova accent comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NovaAccentSource {
    /// Sampled from the cover art of whatever the page shows (stock behaviour).
    #[default]
    Cover,
    /// A single colour for the whole app.
    Fixed,
}

/// How the Nova sidebar sits on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NovaSidebarFill {
    /// Rows float on the page itself (stock behaviour).
    #[default]
    Clear,
    /// A slightly lifted sheet of paper.
    Paper,
    /// A sheet washed with the accent colour.
    Tint,
}

/// The marker behind the selected sidebar row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NovaPuckStyle {
    /// Solid pill with a halftone corner (stock behaviour).
    #[default]
    Print,
    /// Plain solid pill.
    Solid,
    /// Hairline outline only.
    Outline,
}

/// A colour that may differ between the light and the dark tone.
/// An empty string keeps the theme's own colour for that tone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NovaColorPair {
    pub light: String,
    pub dark: String,
}

impl NovaColorPair {
    pub fn new(light: &str, dark: &str) -> Self {
        Self { light: light.into(), dark: dark.into() }
    }

    /// The colour for one tone, `None` when it follows the theme.
    pub fn pick(&self, dark: bool) -> Option<&str> {
        let value = if dark { &self.dark } else { &self.light };
        let value = value.trim();
        (!value.is_empty()).then_some(value)
    }

    pub fn set(&mut self, dark: bool, value: impl Into<String>) {
        if dark {
            self.dark = value.into();
        } else {
            self.light = value.into();
        }
    }

    fn normalize(&mut self) {
        for value in [&mut self.light, &mut self.dark] {
            *value = normalize_hex(value).unwrap_or_default();
        }
    }
}

/// Every knob of the Nova print language.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NovaLook {
    // Colour
    pub paper: NovaColorPair,
    pub ink: NovaColorPair,
    pub accent_source: NovaAccentSource,
    pub accent: NovaColorPair,
    /// How strongly cover hues tint paper and colour fields (`0` grey, `1` stock, `2` vivid).
    pub cover_tint: f32,
    /// Saturation of colour fields and washes.
    pub chroma: f32,
    /// Strength of secondary text against the paper.
    pub contrast: f32,
    /// Strength of hairlines and dividers.
    pub hairline: f32,
    // Print
    pub halftone: bool,
    pub dot_size: f32,
    pub dot_density: f32,
    // Type
    pub font_hei: String,
    pub font_num: String,
    pub text_scale: f32,
    /// Display headlines on top of `text_scale`.
    pub title_scale: f32,
    /// Line height of running text.
    pub leading: f32,
    /// Shifts every Nova font weight, in steps of 100.
    pub weight: f32,
    // Layout
    /// Widest the page column grows, in pixels. [`NOVA_FULL_WIDTH`] and up means no cap.
    pub content_width: f32,
    /// Page side margins.
    pub margin: f32,
    /// Vertical rhythm between page blocks.
    pub spacing: f32,
    /// Height of track list rows.
    pub row_height: f32,
    /// Size of covers and tiles in grids.
    pub cover_scale: f32,
    /// Width of the sidebar.
    pub sidebar_width: f32,
    // Shape
    pub radius: f32,
    /// Opacity of the page paper; below `1` lets the wallpaper show through.
    pub sheet: f32,
    pub sidebar: NovaSidebarFill,
    pub puck: NovaPuckStyle,
    // Motion
    pub motion: f32,
    pub entrance: bool,
    pub ambient: bool,
}

pub const NOVA_FONT_HEI: &str = "MiSans";
pub const NOVA_FONT_NUM: &str = "Inter";
/// The stock page column width.
pub const NOVA_STOCK_WIDTH: f32 = 1440.0;
/// A content width at or above this fills the window.
pub const NOVA_FULL_WIDTH: f32 = 2400.0;

impl Default for NovaLook {
    fn default() -> Self {
        Self {
            paper: NovaColorPair::default(),
            ink: NovaColorPair::default(),
            accent_source: NovaAccentSource::Cover,
            accent: NovaColorPair::new("#315ac6", "#7d9bf0"),
            cover_tint: 1.0,
            chroma: 1.0,
            contrast: 1.0,
            hairline: 1.0,
            halftone: true,
            dot_size: 1.0,
            dot_density: 1.0,
            font_hei: NOVA_FONT_HEI.into(),
            font_num: NOVA_FONT_NUM.into(),
            text_scale: 1.0,
            title_scale: 1.0,
            leading: 1.0,
            weight: 0.0,
            content_width: NOVA_STOCK_WIDTH,
            margin: 1.0,
            spacing: 1.0,
            row_height: 1.0,
            cover_scale: 1.0,
            sidebar_width: 1.0,
            radius: 1.0,
            sheet: 1.0,
            sidebar: NovaSidebarFill::Clear,
            puck: NovaPuckStyle::Print,
            motion: 1.0,
            entrance: true,
            ambient: true,
        }
    }
}

/// Ranges every numeric knob is clamped to, shared by the editor sliders.
pub mod nova_ranges {
    pub const COVER_TINT: (f32, f32) = (0.0, 2.0);
    pub const CHROMA: (f32, f32) = (0.3, 1.7);
    pub const CONTRAST: (f32, f32) = (0.6, 1.5);
    pub const HAIRLINE: (f32, f32) = (0.0, 2.5);
    pub const DOT_SIZE: (f32, f32) = (0.5, 1.8);
    pub const DOT_DENSITY: (f32, f32) = (0.6, 1.6);
    pub const TEXT_SCALE: (f32, f32) = (0.85, 1.25);
    pub const TITLE_SCALE: (f32, f32) = (0.75, 1.35);
    pub const LEADING: (f32, f32) = (0.85, 1.45);
    pub const WEIGHT: (f32, f32) = (-200.0, 200.0);
    pub const CONTENT_WIDTH: (f32, f32) = (960.0, super::NOVA_FULL_WIDTH);
    pub const MARGIN: (f32, f32) = (0.4, 2.0);
    pub const SPACING: (f32, f32) = (0.6, 1.6);
    pub const ROW_HEIGHT: (f32, f32) = (0.8, 1.35);
    pub const COVER_SCALE: (f32, f32) = (0.7, 1.5);
    pub const SIDEBAR_WIDTH: (f32, f32) = (0.8, 1.3);
    pub const RADIUS: (f32, f32) = (0.0, 1.6);
    pub const SHEET: (f32, f32) = (0.35, 1.0);
    pub const MOTION: (f32, f32) = (0.5, 1.8);
}

fn clamp_knob(value: f32, range: (f32, f32), fallback: f32) -> f32 {
    if value.is_finite() { value.clamp(range.0, range.1) } else { fallback }
}

impl NovaLook {
    /// Repairs hand-edited or imported values in place.
    pub fn normalize(&mut self) {
        use nova_ranges as r;
        let d = Self::default();
        self.paper.normalize();
        self.ink.normalize();
        self.accent.normalize();
        if self.accent.light.is_empty() {
            self.accent.light = d.accent.light.clone();
        }
        if self.accent.dark.is_empty() {
            self.accent.dark = d.accent.dark.clone();
        }
        self.cover_tint = clamp_knob(self.cover_tint, r::COVER_TINT, d.cover_tint);
        self.chroma = clamp_knob(self.chroma, r::CHROMA, d.chroma);
        self.contrast = clamp_knob(self.contrast, r::CONTRAST, d.contrast);
        self.hairline = clamp_knob(self.hairline, r::HAIRLINE, d.hairline);
        self.dot_size = clamp_knob(self.dot_size, r::DOT_SIZE, d.dot_size);
        self.dot_density = clamp_knob(self.dot_density, r::DOT_DENSITY, d.dot_density);
        self.text_scale = clamp_knob(self.text_scale, r::TEXT_SCALE, d.text_scale);
        self.title_scale = clamp_knob(self.title_scale, r::TITLE_SCALE, d.title_scale);
        self.leading = clamp_knob(self.leading, r::LEADING, d.leading);
        self.weight = (clamp_knob(self.weight, r::WEIGHT, d.weight) / 100.0).round() * 100.0;
        self.content_width = clamp_knob(self.content_width, r::CONTENT_WIDTH, d.content_width).round();
        self.margin = clamp_knob(self.margin, r::MARGIN, d.margin);
        self.spacing = clamp_knob(self.spacing, r::SPACING, d.spacing);
        self.row_height = clamp_knob(self.row_height, r::ROW_HEIGHT, d.row_height);
        self.cover_scale = clamp_knob(self.cover_scale, r::COVER_SCALE, d.cover_scale);
        self.sidebar_width = clamp_knob(self.sidebar_width, r::SIDEBAR_WIDTH, d.sidebar_width);
        self.radius = clamp_knob(self.radius, r::RADIUS, d.radius);
        self.sheet = clamp_knob(self.sheet, r::SHEET, d.sheet);
        self.motion = clamp_knob(self.motion, r::MOTION, d.motion);
        for (font, fallback) in [(&mut self.font_hei, NOVA_FONT_HEI), (&mut self.font_num, NOVA_FONT_NUM)] {
            let trimmed: String = font.trim().chars().take(96).collect();
            *font = if trimmed.is_empty() { fallback.into() } else { trimmed };
        }
    }

    pub fn normalized(mut self) -> Self {
        self.normalize();
        self
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A named look the user saved, or one of the built-in looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NovaLookPreset {
    pub id: String,
    pub name: String,
    pub look: NovaLook,
    /// The wallpaper saved with the look; `None` leaves the current background alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<crate::AppBackgroundSettings>,
}

impl Default for NovaLookPreset {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), look: NovaLook::default(), background: None }
    }
}

/// Saved looks are capped so a runaway import can not bloat `settings.json`.
pub const MAX_NOVA_LOOK_PRESETS: usize = 48;

/// Drops broken entries, repairs values, and keeps ids unique.
pub fn normalize_nova_look_presets(presets: &mut Vec<NovaLookPreset>) {
    let mut seen = std::collections::HashSet::new();
    presets.retain_mut(|preset| {
        preset.id = preset.id.trim().chars().take(64).collect();
        preset.name = preset.name.trim().chars().take(40).collect();
        preset.look.normalize();
        !preset.id.is_empty() && seen.insert(preset.id.clone())
    });
    for preset in presets.iter_mut() {
        if preset.name.is_empty() {
            preset.name = "未命名外观".into();
        }
    }
    presets.truncate(MAX_NOVA_LOOK_PRESETS);
}

/// `#rgb` / `#rrggbb` (with or without `#`) to lowercase `#rrggbb`.
pub fn normalize_hex(value: &str) -> Option<String> {
    let raw = value.trim().trim_start_matches('#');
    let full = match raw.len() {
        3 => raw.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => raw.to_string(),
        _ => return None,
    };
    full.chars().all(|c| c.is_ascii_hexdigit()).then(|| format!("#{}", full.to_ascii_lowercase()))
}

/// The looks shipped with the app. Their ids start with `builtin:`.
pub fn built_in_nova_looks() -> Vec<NovaLookPreset> {
    let base = NovaLook::default;
    let preset = |id: &str, name: &str, look: NovaLook| NovaLookPreset {
        id: format!("builtin:{id}"),
        name: name.into(),
        look,
        background: None,
    };
    vec![
        preset("nova", "Nova", base()),
        preset("rice-paper", "宣纸", NovaLook {
            paper: NovaColorPair::new("#f3eee2", "#1c1a16"),
            ink: NovaColorPair::new("#2b261f", "#ebe4d6"),
            accent_source: NovaAccentSource::Fixed,
            accent: NovaColorPair::new("#b8432f", "#e0795f"),
            cover_tint: 0.45,
            chroma: 0.85,
            hairline: 1.2,
            dot_size: 0.85,
            radius: 0.55,
            font_num: "Twilight Archive Serif".into(),
            ..base()
        }),
        preset("cyanotype", "蓝晒", NovaLook {
            paper: NovaColorPair::new("#e8eef7", "#0e1a2f"),
            ink: NovaColorPair::new("#142a55", "#dce7fb"),
            accent_source: NovaAccentSource::Fixed,
            accent: NovaColorPair::new("#2756d1", "#7aa2ff"),
            cover_tint: 0.3,
            chroma: 1.2,
            dot_density: 1.25,
            dot_size: 0.9,
            ..base()
        }),
        preset("letterpress", "铅字", NovaLook {
            paper: NovaColorPair::new("#f2f1ee", "#141414"),
            ink: NovaColorPair::new("#121212", "#f0efeb"),
            accent_source: NovaAccentSource::Fixed,
            accent: NovaColorPair::new("#121212", "#f0efeb"),
            cover_tint: 0.0,
            chroma: 0.35,
            contrast: 1.25,
            hairline: 1.8,
            dot_size: 1.45,
            dot_density: 0.8,
            radius: 0.0,
            font_num: "Twilight Deck Mono".into(),
            weight: 100.0,
            title_scale: 1.1,
            puck: NovaPuckStyle::Outline,
            ..base()
        }),
        preset("night-press", "夜印", NovaLook {
            paper: NovaColorPair::new("#ecebf0", "#0d0d10"),
            ink: NovaColorPair::new("#16161c", "#f4f3f8"),
            cover_tint: 1.35,
            chroma: 1.3,
            contrast: 1.2,
            hairline: 1.4,
            radius: 0.7,
            sidebar: NovaSidebarFill::Paper,
            ..base()
        }),
        preset("candy", "糖纸", NovaLook {
            cover_tint: 1.8,
            chroma: 1.55,
            contrast: 0.9,
            dot_size: 1.2,
            radius: 1.5,
            sidebar: NovaSidebarFill::Tint,
            puck: NovaPuckStyle::Solid,
            motion: 1.15,
            ..base()
        }),
        preset("quiet", "素", NovaLook {
            cover_tint: 0.6,
            chroma: 0.75,
            hairline: 0.6,
            halftone: false,
            radius: 0.8,
            puck: NovaPuckStyle::Solid,
            motion: 0.8,
            ambient: false,
            ..base()
        }),
        preset("vellum", "透写纸", NovaLook {
            sheet: 0.72,
            cover_tint: 0.8,
            hairline: 1.3,
            sidebar: NovaSidebarFill::Paper,
            ..base()
        }),
        preset("airy", "疏朗", NovaLook {
            title_scale: 1.12,
            leading: 1.15,
            weight: -100.0,
            margin: 1.5,
            spacing: 1.3,
            row_height: 1.1,
            cover_scale: 1.2,
            hairline: 0.7,
            ..base()
        }),
        preset("compact", "紧排", NovaLook {
            text_scale: 0.95,
            title_scale: 0.88,
            leading: 0.92,
            content_width: 1680.0,
            margin: 0.6,
            spacing: 0.75,
            row_height: 0.85,
            cover_scale: 0.82,
            sidebar_width: 0.88,
            radius: 0.7,
            ..base()
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_round_trips_and_is_default() {
        let json = serde_json::to_string(&NovaLook::default()).unwrap();
        let back: NovaLook = serde_json::from_str(&json).unwrap();
        assert!(back.is_default());
        let empty: NovaLook = serde_json::from_str("{}").unwrap();
        assert!(empty.is_default());
    }

    #[test]
    fn normalize_clamps_and_repairs() {
        let mut look = NovaLook {
            radius: 9.0,
            motion: f32::NAN,
            paper: NovaColorPair::new("ABC", "nope"),
            font_hei: "  ".into(),
            ..NovaLook::default()
        };
        look.normalize();
        assert_eq!(look.radius, nova_ranges::RADIUS.1);
        assert_eq!(look.motion, 1.0);
        assert_eq!(look.paper.light, "#aabbcc");
        assert_eq!(look.paper.dark, "");
        assert_eq!(look.font_hei, NOVA_FONT_HEI);
    }

    #[test]
    fn built_ins_are_normal_and_unique() {
        let looks = built_in_nova_looks();
        let mut ids = std::collections::HashSet::new();
        for preset in &looks {
            assert!(ids.insert(preset.id.clone()));
            assert_eq!(preset.look.clone().normalized(), preset.look, "{}", preset.id);
        }
    }

    #[test]
    fn presets_drop_duplicates() {
        let mut presets = vec![
            NovaLookPreset { id: "a".into(), name: "".into(), look: NovaLook::default(), background: None },
            NovaLookPreset { id: "a".into(), name: "x".into(), look: NovaLook::default(), background: None },
            NovaLookPreset { id: " ".into(), name: "y".into(), look: NovaLook::default(), background: None },
        ];
        normalize_nova_look_presets(&mut presets);
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "未命名外观");
    }
}
