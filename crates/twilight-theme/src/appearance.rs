//! Appearance layers (`7 scopes x 2 tones`), Liquid Glass contracts & transmit/luma tables,
//! app background & card appearance resolvers, and host material policies.

use crate::assets::is_theme_image_source;
use crate::color::{ensure_theme_text_contrast, theme_contrast_ratio};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use url::Url;

/// Minimum wallpaper reading fade fraction (`src/shared/materials.ts`).
pub const MIN_READING_FADE: f64 = 0.66;

/// Specular highlight map multiplier cap (`src/shared/liquidGlass.ts`).
pub const LIQUID_GLASS_SPECULAR_MAP_CEILING: f64 = 0.55;

/// Maximum expanded visible liquid glass surfaces before budget downgrade.
pub const LIQUID_GLASS_MAX_VISIBLE_EXPANDED_SURFACES: usize = 24;

// ---------------------------------------------------------------------------
// 7 Scopes x 2 Tones (`src/shared/appearanceLayers.ts`)
// ---------------------------------------------------------------------------

/// All 7 widget layer customization scopes (`inner-panel` .. `card`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AppearanceLayerScope {
    #[serde(rename = "inner-panel")]
    InnerPanel,
    #[serde(rename = "outer-panel")]
    OuterPanel,
    #[serde(rename = "controls")]
    Controls,
    #[serde(rename = "navigation")]
    Navigation,
    #[serde(rename = "material")]
    Material,
    #[serde(rename = "player-bar")]
    PlayerBar,
    #[serde(rename = "card")]
    Card,
}

impl AppearanceLayerScope {
    /// Returns the kebab-case scope string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InnerPanel => "inner-panel",
            Self::OuterPanel => "outer-panel",
            Self::Controls => "controls",
            Self::Navigation => "navigation",
            Self::Material => "material",
            Self::PlayerBar => "player-bar",
            Self::Card => "card",
        }
    }

    /// Parses a scope string.
    pub fn from_str_id(value: &str) -> Option<Self> {
        APPEARANCE_LAYER_SCOPES
            .iter()
            .copied()
            .find(|s| s.as_str() == value)
    }
}

/// Ordered array of all 7 `APPEARANCE_LAYER_SCOPES`.
pub const APPEARANCE_LAYER_SCOPES: &[AppearanceLayerScope] = &[
    AppearanceLayerScope::InnerPanel,
    AppearanceLayerScope::OuterPanel,
    AppearanceLayerScope::Controls,
    AppearanceLayerScope::Navigation,
    AppearanceLayerScope::Material,
    AppearanceLayerScope::PlayerBar,
    AppearanceLayerScope::Card,
];

/// Binary tone selector for `AppearanceLayersSettings` and `LiquidGlassSettings`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceLayerTone {
    #[default]
    Light,
    Dark,
}

impl AppearanceLayerTone {
    /// Returns `"light"` or `"dark"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// Animated ambient motion on an `AppearanceEffectLayer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceEffectMotion {
    #[default]
    None,
    Breathe,
    Drift,
}

/// Per-component material override mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ComponentMaterialMode {
    #[default]
    Theme,
    Solid,
    Frosted,
    LiquidGlass,
}

/// Material color source selection (`auto` or `custom`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ComponentMaterialColorSource {
    #[default]
    Auto,
    Custom,
}

/// Inside vs outside bounding placement for decoration/skin layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LayerPlacement {
    Inside,
    #[default]
    Outside,
}

/// Box fit mode for custom component skin artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SkinFitMode {
    #[default]
    Fill,
    Contain,
    Cover,
}

/// Per-scope material parameters (`ComponentMaterialSettings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ComponentMaterialSettings {
    pub mode: ComponentMaterialMode,
    pub color_source: ComponentMaterialColorSource,
    pub color: String,
    pub opacity: f64,
    pub blur: f64,
    pub saturation: f64,
    pub refraction: f64,
}

impl Default for ComponentMaterialSettings {
    fn default() -> Self {
        Self::default_for(AppearanceLayerTone::Light)
    }
}

impl ComponentMaterialSettings {
    /// Returns the default material settings for `tone`.
    pub fn default_for(tone: AppearanceLayerTone) -> Self {
        Self {
            mode: ComponentMaterialMode::Theme,
            color_source: ComponentMaterialColorSource::Auto,
            color: match tone {
                AppearanceLayerTone::Dark => "#202226".into(),
                AppearanceLayerTone::Light => "#ffffff".into(),
            },
            opacity: 58.0,
            blur: 20.0,
            saturation: 115.0,
            refraction: 2.0,
        }
    }
}

/// Base body color overlay layer (`AppearanceBodyLayer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceBodyLayer {
    pub enabled: bool,
    pub color: String,
    pub opacity: f64,
}

impl Default for AppearanceBodyLayer {
    fn default() -> Self {
        Self {
            enabled: false,
            color: "#ffffff".into(),
            opacity: 100.0,
        }
    }
}

/// Glow / halo effect layer (`AppearanceEffectLayer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceEffectLayer {
    pub enabled: bool,
    pub color: String,
    pub opacity: f64,
    pub image: String,
    pub image_scale: f64,
    pub image_x: f64,
    pub image_y: f64,
    pub spread: f64,
    pub blur: f64,
    pub motion: AppearanceEffectMotion,
    pub placement: LayerPlacement,
}

impl Default for AppearanceEffectLayer {
    fn default() -> Self {
        Self {
            enabled: false,
            color: "#637695".into(),
            opacity: 30.0,
            image: String::new(),
            image_scale: 100.0,
            image_x: 0.0,
            image_y: 0.0,
            spread: 6.0,
            blur: 16.0,
            motion: AppearanceEffectMotion::None,
            placement: LayerPlacement::Outside,
        }
    }
}

/// 9-slice outward extension percentages (`0..=45%`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SkinFrameInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// Custom graphic skin layer (`AppearanceSkinLayer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceSkinLayer {
    pub enabled: bool,
    pub image: String,
    pub opacity: f64,
    pub scale: f64,
    pub x: f64,
    pub y: f64,
    pub placement: LayerPlacement,
    pub fit: SkinFitMode,
    pub frame: SkinFrameInsets,
}

impl Default for AppearanceSkinLayer {
    fn default() -> Self {
        Self {
            enabled: false,
            image: String::new(),
            opacity: 100.0,
            scale: 100.0,
            x: 0.0,
            y: 0.0,
            placement: LayerPlacement::Outside,
            fit: SkinFitMode::Fill,
            frame: SkinFrameInsets::default(),
        }
    }
}

/// All 4 visual channels for one scope and tone (`material`, `body`, `effect`, `skin`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceControlLayers {
    pub material: ComponentMaterialSettings,
    pub body: AppearanceBodyLayer,
    pub effect: AppearanceEffectLayer,
    pub skin: AppearanceSkinLayer,
}

impl Default for AppearanceControlLayers {
    fn default() -> Self {
        Self::default_for(AppearanceLayerTone::Light)
    }
}

impl AppearanceControlLayers {
    /// Returns the default layer stack for `tone`.
    pub fn default_for(tone: AppearanceLayerTone) -> Self {
        let base_color = match tone {
            AppearanceLayerTone::Dark => "#202226",
            AppearanceLayerTone::Light => "#ffffff",
        };
        let effect_color = match tone {
            AppearanceLayerTone::Dark => "#aab6d2",
            AppearanceLayerTone::Light => "#637695",
        };
        Self {
            material: ComponentMaterialSettings::default_for(tone),
            body: AppearanceBodyLayer {
                enabled: false,
                color: base_color.into(),
                opacity: 100.0,
            },
            skin: AppearanceSkinLayer {
                enabled: false,
                image: String::new(),
                opacity: 100.0,
                scale: 100.0,
                x: 0.0,
                y: 0.0,
                placement: LayerPlacement::Outside,
                fit: SkinFitMode::Fill,
                frame: SkinFrameInsets::default(),
            },
            effect: AppearanceEffectLayer {
                enabled: false,
                color: effect_color.into(),
                opacity: 30.0,
                image: String::new(),
                image_scale: 100.0,
                image_x: 0.0,
                image_y: 0.0,
                spread: 6.0,
                blur: 16.0,
                motion: AppearanceEffectMotion::None,
                placement: LayerPlacement::Outside,
            },
        }
    }
}

/// Light and dark `AppearanceControlLayers` pair stored per scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceScopeTones {
    pub light: AppearanceControlLayers,
    pub dark: AppearanceControlLayers,
}

impl Default for AppearanceScopeTones {
    fn default() -> Self {
        Self {
            light: AppearanceControlLayers::default_for(AppearanceLayerTone::Light),
            dark: AppearanceControlLayers::default_for(AppearanceLayerTone::Dark),
        }
    }
}

/// Full `7 scopes x 2 tones` appearance layers configuration (`version: 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceLayersSettings {
    pub version: u32,
    pub inner_radius: f64,
    pub scopes: IndexMap<AppearanceLayerScope, AppearanceScopeTones>,
}

impl Default for AppearanceLayersSettings {
    fn default() -> Self {
        default_appearance_layers()
    }
}

/// Constructs `defaultAppearanceLayers()` containing all 7 scopes x 2 tones.
pub fn default_appearance_layers() -> AppearanceLayersSettings {
    let mut scopes = IndexMap::new();
    for &scope in APPEARANCE_LAYER_SCOPES {
        scopes.insert(scope, AppearanceScopeTones::default());
    }
    AppearanceLayersSettings {
        version: 1,
        inner_radius: 8.0,
        scopes,
    }
}

/// Normalizes an untrusted JSON object into validated `AppearanceLayersSettings`,
/// performing legacy `effect.image` -> `skin` migration for non-`controls` scopes.
pub fn normalize_appearance_layers_json(raw: &serde_json::Value) -> AppearanceLayersSettings {
    let mut result = default_appearance_layers();
    let Some(obj) = raw.as_object() else {
        return result;
    };
    result.inner_radius = clamp_bounded(obj.get("innerRadius"), 0.0, 48.0, result.inner_radius);
    let scopes_obj = obj.get("scopes").and_then(|v| v.as_object());

    for &scope in APPEARANCE_LAYER_SCOPES {
        let tones_obj = scopes_obj
            .and_then(|s| s.get(scope.as_str()))
            .and_then(|v| v.as_object());
        let entry = result
            .scopes
            .entry(scope)
            .or_insert_with(AppearanceScopeTones::default);

        for tone in [AppearanceLayerTone::Light, AppearanceLayerTone::Dark] {
            let fallback = AppearanceControlLayers::default_for(tone);
            let raw_layers = tones_obj
                .and_then(|t| t.get(tone.as_str()))
                .and_then(|v| v.as_object());
            let target = match tone {
                AppearanceLayerTone::Light => &mut entry.light,
                AppearanceLayerTone::Dark => &mut entry.dark,
            };

            let material =
                normalize_component_material_json(raw_layers.and_then(|l| l.get("material")), tone);
            let body = normalize_body_layer(raw_layers.and_then(|l| l.get("body")), &fallback.body);

            let raw_effect = raw_layers.and_then(|l| l.get("effect"));
            let raw_effect_obj = raw_effect.and_then(|v| v.as_object());
            let legacy_image = raw_effect_obj
                .and_then(|e| e.get("image"))
                .and_then(|v| v.as_str())
                .filter(|s| is_theme_image_source(s))
                .unwrap_or("")
                .to_string();
            let has_skin = raw_layers.and_then(|l| l.get("skin")).is_some();
            let migrate_image =
                scope != AppearanceLayerScope::Controls && !has_skin && !legacy_image.is_empty();

            let skin = if migrate_image {
                let eff_obj = raw_effect_obj;
                AppearanceSkinLayer {
                    enabled: eff_obj
                        .and_then(|e| e.get("enabled"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    image: legacy_image.clone(),
                    opacity: clamp_bounded(
                        eff_obj.and_then(|e| e.get("opacity")),
                        0.0,
                        100.0,
                        fallback.skin.opacity,
                    ),
                    scale: clamp_bounded(
                        eff_obj.and_then(|e| e.get("imageScale")),
                        20.0,
                        300.0,
                        fallback.skin.scale,
                    ),
                    x: clamp_bounded(
                        eff_obj.and_then(|e| e.get("imageX")),
                        -100.0,
                        100.0,
                        fallback.skin.x,
                    ),
                    y: clamp_bounded(
                        eff_obj.and_then(|e| e.get("imageY")),
                        -100.0,
                        100.0,
                        fallback.skin.y,
                    ),
                    placement: if eff_obj
                        .and_then(|e| e.get("placement"))
                        .and_then(|v| v.as_str())
                        == Some("inside")
                    {
                        LayerPlacement::Inside
                    } else {
                        LayerPlacement::Outside
                    },
                    fit: SkinFitMode::Contain,
                    frame: SkinFrameInsets::default(),
                }
            } else {
                normalize_skin_layer(raw_layers.and_then(|l| l.get("skin")), &fallback.skin)
            };

            let effect_body = normalize_body_layer(
                raw_effect,
                &AppearanceBodyLayer {
                    enabled: fallback.effect.enabled,
                    color: fallback.effect.color.clone(),
                    opacity: fallback.effect.opacity,
                },
            );
            let effect = AppearanceEffectLayer {
                enabled: if migrate_image {
                    false
                } else {
                    effect_body.enabled
                },
                color: effect_body.color,
                opacity: effect_body.opacity,
                image: legacy_image,
                image_scale: clamp_bounded(
                    raw_effect_obj.and_then(|e| e.get("imageScale")),
                    20.0,
                    300.0,
                    fallback.effect.image_scale,
                ),
                image_x: clamp_bounded(
                    raw_effect_obj.and_then(|e| e.get("imageX")),
                    -100.0,
                    100.0,
                    fallback.effect.image_x,
                ),
                image_y: clamp_bounded(
                    raw_effect_obj.and_then(|e| e.get("imageY")),
                    -100.0,
                    100.0,
                    fallback.effect.image_y,
                ),
                spread: clamp_bounded(
                    raw_effect_obj.and_then(|e| e.get("spread")),
                    0.0,
                    48.0,
                    fallback.effect.spread,
                ),
                blur: clamp_bounded(
                    raw_effect_obj.and_then(|e| e.get("blur")),
                    0.0,
                    64.0,
                    fallback.effect.blur,
                ),
                motion: match raw_effect_obj
                    .and_then(|e| e.get("motion"))
                    .and_then(|v| v.as_str())
                {
                    Some("breathe") => AppearanceEffectMotion::Breathe,
                    Some("drift") => AppearanceEffectMotion::Drift,
                    _ => AppearanceEffectMotion::None,
                },
                placement: match raw_effect_obj
                    .and_then(|e| e.get("placement"))
                    .and_then(|v| v.as_str())
                {
                    Some("inside") => LayerPlacement::Inside,
                    _ => LayerPlacement::Outside,
                },
            };

            *target = AppearanceControlLayers {
                material,
                body,
                effect,
                skin,
            };
        }
    }

    result
}

/// Normalizes `ComponentMaterialSettings` from JSON.
pub fn normalize_component_material_json(
    raw: Option<&serde_json::Value>,
    tone: AppearanceLayerTone,
) -> ComponentMaterialSettings {
    let defaults = ComponentMaterialSettings::default_for(tone);
    let Some(obj) = raw.and_then(|v| v.as_object()) else {
        return defaults;
    };
    ComponentMaterialSettings {
        mode: match obj.get("mode").and_then(|v| v.as_str()) {
            Some("solid") => ComponentMaterialMode::Solid,
            Some("frosted") => ComponentMaterialMode::Frosted,
            Some("liquidGlass") => ComponentMaterialMode::LiquidGlass,
            _ => ComponentMaterialMode::Theme,
        },
        color_source: if obj.get("colorSource").and_then(|v| v.as_str()) == Some("custom") {
            ComponentMaterialColorSource::Custom
        } else {
            ComponentMaterialColorSource::Auto
        },
        color: normalize_strict_six_hex(obj.get("color").and_then(|v| v.as_str()), &defaults.color),
        opacity: clamp_bounded(obj.get("opacity"), 0.0, 100.0, defaults.opacity),
        blur: clamp_bounded(obj.get("blur"), 0.0, 40.0, defaults.blur),
        saturation: clamp_bounded(obj.get("saturation"), 50.0, 180.0, defaults.saturation),
        refraction: clamp_bounded(obj.get("refraction"), 0.0, 8.0, defaults.refraction),
    }
}

fn normalize_body_layer(
    raw: Option<&serde_json::Value>,
    fallback: &AppearanceBodyLayer,
) -> AppearanceBodyLayer {
    let Some(obj) = raw.and_then(|v| v.as_object()) else {
        return fallback.clone();
    };
    AppearanceBodyLayer {
        enabled: obj.get("enabled").and_then(|v| v.as_bool()) == Some(true),
        color: normalize_strict_six_hex(obj.get("color").and_then(|v| v.as_str()), &fallback.color),
        opacity: clamp_bounded(obj.get("opacity"), 0.0, 100.0, fallback.opacity),
    }
}

fn normalize_skin_layer(
    raw: Option<&serde_json::Value>,
    fallback: &AppearanceSkinLayer,
) -> AppearanceSkinLayer {
    let Some(obj) = raw.and_then(|v| v.as_object()) else {
        return fallback.clone();
    };
    let frame = obj.get("frame").and_then(|v| v.as_object());
    AppearanceSkinLayer {
        enabled: obj.get("enabled").and_then(|v| v.as_bool()) == Some(true),
        image: obj
            .get("image")
            .and_then(|v| v.as_str())
            .filter(|s| is_theme_image_source(s))
            .unwrap_or("")
            .to_string(),
        opacity: clamp_bounded(obj.get("opacity"), 0.0, 100.0, fallback.opacity),
        scale: clamp_bounded(obj.get("scale"), 20.0, 300.0, fallback.scale),
        x: clamp_bounded(obj.get("x"), -100.0, 100.0, fallback.x),
        y: clamp_bounded(obj.get("y"), -100.0, 100.0, fallback.y),
        placement: if obj.get("placement").and_then(|v| v.as_str()) == Some("inside") {
            LayerPlacement::Inside
        } else {
            LayerPlacement::Outside
        },
        fit: match obj.get("fit").and_then(|v| v.as_str()) {
            Some("contain") => SkinFitMode::Contain,
            Some("cover") => SkinFitMode::Cover,
            _ => SkinFitMode::Fill,
        },
        frame: SkinFrameInsets {
            top: clamp_bounded(frame.and_then(|f| f.get("top")), 0.0, 45.0, 0.0),
            right: clamp_bounded(frame.and_then(|f| f.get("right")), 0.0, 45.0, 0.0),
            bottom: clamp_bounded(frame.and_then(|f| f.get("bottom")), 0.0, 45.0, 0.0),
            left: clamp_bounded(frame.and_then(|f| f.get("left")), 0.0, 45.0, 0.0),
        },
    }
}

// ---------------------------------------------------------------------------
// Liquid Glass & Bohr Optical Contracts (`src/shared/liquidGlass.ts`, `PlayerBar.css`)
// ---------------------------------------------------------------------------

/// Global surface material switch (`standard | transparent | liquidGlass`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceMaterial {
    #[default]
    Standard,
    Transparent,
    LiquidGlass,
}

impl SurfaceMaterial {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Transparent => "transparent",
            Self::LiquidGlass => "liquidGlass",
        }
    }
}

/// Liquid Glass spatial coverage mode (`functional` chrome vs legacy `expanded` cards).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LiquidGlassCoverage {
    #[default]
    Functional,
    Expanded,
}

pub type LiquidGlassTone = AppearanceLayerTone;

/// Liquid Glass optical tuning bounds (`LIQUID_GLASS_BOUNDS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumericBound {
    pub min: f64,
    pub max: f64,
}

pub struct LiquidGlassBounds {
    pub displacement_scale: NumericBound,
    pub blur_amount: NumericBound,
    pub saturation: NumericBound,
    pub aberration_intensity: NumericBound,
    pub elasticity: NumericBound,
    pub specular_opacity: NumericBound,
    pub tint_opacity: NumericBound,
}

/// Exact optical bounds from `src/shared/liquidGlass.ts`.
pub const LIQUID_GLASS_BOUNDS: LiquidGlassBounds = LiquidGlassBounds {
    displacement_scale: NumericBound {
        min: 0.0,
        max: 100.0,
    },
    blur_amount: NumericBound {
        min: 0.0,
        max: 40.0,
    },
    saturation: NumericBound {
        min: 80.0,
        max: 200.0,
    },
    aberration_intensity: NumericBound { min: 0.0, max: 8.0 },
    elasticity: NumericBound {
        min: 0.0,
        max: 100.0,
    },
    specular_opacity: NumericBound {
        min: 0.0,
        max: 100.0,
    },
    tint_opacity: NumericBound {
        min: 0.0,
        max: 100.0,
    },
};

/// Optical glass parameters for a single tone (`LiquidGlassTheme`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidGlassTheme {
    pub displacement_scale: f64,
    pub blur_amount: f64,
    pub saturation: f64,
    pub aberration_intensity: f64,
    pub elasticity: f64,
    pub specular_opacity: f64,
    pub tint_opacity: f64,
}

impl Default for LiquidGlassTheme {
    fn default() -> Self {
        DEFAULT_LIQUID_GLASS_LIGHT
    }
}

/// Default light-tone Liquid Glass profile (`DEFAULT_LIQUID_GLASS_LIGHT`).
pub const DEFAULT_LIQUID_GLASS_LIGHT: LiquidGlassTheme = LiquidGlassTheme {
    displacement_scale: 95.0,
    blur_amount: 5.0,
    saturation: 150.0,
    aberration_intensity: 1.1,
    elasticity: 12.0,
    specular_opacity: 74.0,
    tint_opacity: 4.0,
};

/// Default dark-tone Liquid Glass profile (`DEFAULT_LIQUID_GLASS_DARK`).
pub const DEFAULT_LIQUID_GLASS_DARK: LiquidGlassTheme = LiquidGlassTheme {
    displacement_scale: 100.0,
    blur_amount: 5.0,
    saturation: 155.0,
    aberration_intensity: 1.2,
    elasticity: 10.0,
    specular_opacity: 76.0,
    tint_opacity: 4.0,
};

/// Legacy homepage hero cards liquid glass settings (`LiquidGlassHomeCardsSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidGlassHomeCardsSettings {
    pub enabled: bool,
    pub over_light: bool,
    pub light: LiquidGlassTheme,
    pub dark: LiquidGlassTheme,
}

impl Default for LiquidGlassHomeCardsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            over_light: false,
            light: DEFAULT_LIQUID_GLASS_LIGHT,
            dark: DEFAULT_LIQUID_GLASS_DARK,
        }
    }
}

/// Complete Liquid Glass configuration (`LiquidGlassSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiquidGlassSettings {
    pub coverage: LiquidGlassCoverage,
    pub follow_pointer: bool,
    pub over_light: bool,
    pub adaptive_tone: bool,
    pub light: LiquidGlassTheme,
    pub dark: LiquidGlassTheme,
    pub navigation_enabled: bool,
    pub full_navigation_enabled: bool,
    pub titlebar_enabled: bool,
    pub playbar_enabled: bool,
    pub settings_navigation_enabled: bool,
    pub home_cards: LiquidGlassHomeCardsSettings,
}

impl Default for LiquidGlassSettings {
    fn default() -> Self {
        Self {
            coverage: LiquidGlassCoverage::Functional,
            follow_pointer: true,
            over_light: false,
            adaptive_tone: true,
            light: DEFAULT_LIQUID_GLASS_LIGHT,
            dark: DEFAULT_LIQUID_GLASS_DARK,
            navigation_enabled: false,
            full_navigation_enabled: false,
            titlebar_enabled: false,
            playbar_enabled: false,
            settings_navigation_enabled: false,
            home_cards: LiquidGlassHomeCardsSettings::default(),
        }
    }
}

/// Per-channel optical refraction scale tuple (`resolveChannelScales`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidGlassChannelScales {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

/// Exact playbar transmission / luma / rim parameters from `PlayerBar.css`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidGlassTransmissionProfile {
    pub transmit: f64,
    pub transmit_sat: f64,
    pub luma: f64,
    pub rim_strength: f64,
    pub top_wash_alpha: f64,
    pub bottom_density_alpha: f64,
    pub shade_alpha: f64,
    pub drop_near_alpha: f64,
    pub drop_alpha: f64,
    pub surface_alpha_default: f64,
}

/// Light tone playbar transmission constants (`PlayerBar.css` lines 1509-1517).
pub const LIQUID_GLASS_TRANSMISSION_LIGHT: LiquidGlassTransmissionProfile =
    LiquidGlassTransmissionProfile {
        transmit: 0.5,
        transmit_sat: 0.62,
        luma: 1.4,
        rim_strength: 0.55,
        top_wash_alpha: 0.11,
        bottom_density_alpha: 0.1,
        shade_alpha: 0.08,
        drop_near_alpha: 0.07,
        drop_alpha: 0.16,
        surface_alpha_default: 0.12,
    };

/// Dark tone playbar transmission constants (`PlayerBar.css` lines 1617-1628).
pub const LIQUID_GLASS_TRANSMISSION_DARK: LiquidGlassTransmissionProfile =
    LiquidGlassTransmissionProfile {
        transmit: 0.6,
        transmit_sat: 1.0,
        luma: 0.66,
        rim_strength: 0.5,
        top_wash_alpha: 0.05,
        bottom_density_alpha: 0.1,
        shade_alpha: 0.16,
        drop_near_alpha: 0.16,
        drop_alpha: 0.36,
        surface_alpha_default: 0.12,
    };

/// Resolves transmission/luma constants for `tone`.
pub const fn liquid_glass_transmission(
    tone: LiquidGlassTone,
) -> &'static LiquidGlassTransmissionProfile {
    match tone {
        LiquidGlassTone::Light => &LIQUID_GLASS_TRANSMISSION_LIGHT,
        LiquidGlassTone::Dark => &LIQUID_GLASS_TRANSMISSION_DARK,
    }
}

/// Resolves active optical chrome profile tone (`resolveLiquidGlassTone`).
pub fn resolve_liquid_glass_tone(
    tone: LiquidGlassTone,
    over_light: bool,
    adaptive_tone_enabled: bool,
    sampled_adaptive_tone: Option<&str>,
) -> LiquidGlassTone {
    if tone == LiquidGlassTone::Dark
        || over_light
        || (adaptive_tone_enabled && sampled_adaptive_tone == Some("dark"))
    {
        LiquidGlassTone::Dark
    } else {
        LiquidGlassTone::Light
    }
}

/// Normalizes a `LiquidGlassSettings` to functional runtime policy (keeps legacy homeCards disabled).
pub fn functional_liquid_glass_settings(mut settings: LiquidGlassSettings) -> LiquidGlassSettings {
    settings.coverage = LiquidGlassCoverage::Functional;
    settings.home_cards.enabled = false;
    settings
}

/// Restrained expanded-surface liquid glass derivative (`resolveExpandedLiquidGlassTheme`).
pub fn resolve_expanded_liquid_glass_theme(theme: LiquidGlassTheme) -> LiquidGlassTheme {
    LiquidGlassTheme {
        displacement_scale: theme.displacement_scale.min(35.0),
        blur_amount: theme.blur_amount.min(16.0),
        saturation: theme.saturation.min(150.0),
        aberration_intensity: theme.aberration_intensity.min(0.5),
        elasticity: 0.0,
        specular_opacity: theme.specular_opacity.min(36.0),
        tint_opacity: theme.tint_opacity,
    }
}

/// Computes per-channel chromatic dispersion scales (`resolveChannelScales`).
pub fn resolve_channel_scales(
    base_scale: f64,
    aberration_intensity: f64,
) -> LiquidGlassChannelScales {
    let base = base_scale.max(0.0);
    let step = aberration_intensity.max(0.0) * 0.05;
    LiquidGlassChannelScales {
        red: base,
        green: (base * (1.0 - step)).max(0.0),
        blue: (base * (1.0 - step * 2.0)).max(0.0),
    }
}

/// Post-blend channel softening blur (`resolveAberrationBlur`).
pub fn resolve_aberration_blur(aberration_intensity: f64) -> f64 {
    (0.5 - aberration_intensity.max(0.0) * 0.1).max(0.1)
}

/// Scales user `specularOpacity` (`0..100`) to SVG filter strength capped at `0.55`.
pub fn resolve_specular_map_strength(specular_opacity: f64) -> f64 {
    if !specular_opacity.is_finite() {
        return if specular_opacity.is_sign_positive() && specular_opacity.is_infinite() {
            LIQUID_GLASS_SPECULAR_MAP_CEILING
        } else {
            0.0
        };
    }
    let normalized = specular_opacity.clamp(0.0, 100.0) / 100.0;
    normalized * LIQUID_GLASS_SPECULAR_MAP_CEILING
}

/// Clamps raw JSON into a validated `LiquidGlassSettings`.
pub fn normalize_liquid_glass_json(raw: &serde_json::Value) -> LiquidGlassSettings {
    let Some(obj) = raw.as_object() else {
        return LiquidGlassSettings::default();
    };
    let hc = obj.get("homeCards").and_then(|v| v.as_object());
    LiquidGlassSettings {
        coverage: if obj.get("coverage").and_then(|v| v.as_str()) == Some("expanded") {
            LiquidGlassCoverage::Expanded
        } else {
            LiquidGlassCoverage::Functional
        },
        follow_pointer: obj.get("followPointer").and_then(|v| v.as_bool()) != Some(false),
        over_light: obj.get("overLight").and_then(|v| v.as_bool()) == Some(true),
        adaptive_tone: obj.get("adaptiveTone").and_then(|v| v.as_bool()) != Some(false),
        light: normalize_liquid_glass_theme_json(obj.get("light"), DEFAULT_LIQUID_GLASS_LIGHT),
        dark: normalize_liquid_glass_theme_json(obj.get("dark"), DEFAULT_LIQUID_GLASS_DARK),
        navigation_enabled: obj.get("navigationEnabled").and_then(|v| v.as_bool()) == Some(true),
        full_navigation_enabled: obj.get("fullNavigationEnabled").and_then(|v| v.as_bool()) == Some(true),
        titlebar_enabled: obj.get("titlebarEnabled").and_then(|v| v.as_bool()) == Some(true),
        playbar_enabled: obj.get("playbarEnabled").and_then(|v| v.as_bool()) == Some(true),
        settings_navigation_enabled: obj
            .get("settingsNavigationEnabled")
            .and_then(|v| v.as_bool())
            == Some(true),
        home_cards: LiquidGlassHomeCardsSettings {
            enabled: hc.and_then(|h| h.get("enabled")).and_then(|v| v.as_bool()) == Some(true),
            over_light: hc
                .and_then(|h| h.get("overLight"))
                .and_then(|v| v.as_bool())
                == Some(true),
            light: normalize_liquid_glass_theme_json(
                hc.and_then(|h| h.get("light")),
                DEFAULT_LIQUID_GLASS_LIGHT,
            ),
            dark: normalize_liquid_glass_theme_json(
                hc.and_then(|h| h.get("dark")),
                DEFAULT_LIQUID_GLASS_DARK,
            ),
        },
    }
}

/// Normalizes a single `LiquidGlassTheme` against `LIQUID_GLASS_BOUNDS`.
pub fn normalize_liquid_glass_theme_json(
    raw: Option<&serde_json::Value>,
    defaults: LiquidGlassTheme,
) -> LiquidGlassTheme {
    let Some(obj) = raw.and_then(|v| v.as_object()) else {
        return defaults;
    };
    LiquidGlassTheme {
        displacement_scale: clamp_bounded(
            obj.get("displacementScale"),
            LIQUID_GLASS_BOUNDS.displacement_scale.min,
            LIQUID_GLASS_BOUNDS.displacement_scale.max,
            defaults.displacement_scale,
        ),
        blur_amount: clamp_bounded(
            obj.get("blurAmount"),
            LIQUID_GLASS_BOUNDS.blur_amount.min,
            LIQUID_GLASS_BOUNDS.blur_amount.max,
            defaults.blur_amount,
        ),
        saturation: clamp_bounded(
            obj.get("saturation"),
            LIQUID_GLASS_BOUNDS.saturation.min,
            LIQUID_GLASS_BOUNDS.saturation.max,
            defaults.saturation,
        ),
        aberration_intensity: clamp_bounded(
            obj.get("aberrationIntensity"),
            LIQUID_GLASS_BOUNDS.aberration_intensity.min,
            LIQUID_GLASS_BOUNDS.aberration_intensity.max,
            defaults.aberration_intensity,
        ),
        elasticity: clamp_bounded(
            obj.get("elasticity"),
            LIQUID_GLASS_BOUNDS.elasticity.min,
            LIQUID_GLASS_BOUNDS.elasticity.max,
            defaults.elasticity,
        ),
        specular_opacity: clamp_bounded(
            obj.get("specularOpacity"),
            LIQUID_GLASS_BOUNDS.specular_opacity.min,
            LIQUID_GLASS_BOUNDS.specular_opacity.max,
            defaults.specular_opacity,
        ),
        tint_opacity: clamp_bounded(
            obj.get("tintOpacity"),
            LIQUID_GLASS_BOUNDS.tint_opacity.min,
            LIQUID_GLASS_BOUNDS.tint_opacity.max,
            defaults.tint_opacity,
        ),
    }
}

/// Emits `--te-lg-*` CSS custom properties for `theme`.
pub fn liquid_glass_css_variables(theme: &LiquidGlassTheme) -> IndexMap<String, String> {
    liquid_glass_css_variables_with_prefix(theme, "--te-lg")
}

/// Emits `--te-home-lg-*` CSS custom properties for `theme`.
pub fn liquid_glass_home_card_css_variables(theme: &LiquidGlassTheme) -> IndexMap<String, String> {
    liquid_glass_css_variables_with_prefix(theme, "--te-home-lg")
}

/// Emits `--te-lg-expanded-*` CSS custom properties using restrained expanded bounds.
pub fn liquid_glass_expanded_css_variables(theme: &LiquidGlassTheme) -> IndexMap<String, String> {
    let expanded = resolve_expanded_liquid_glass_theme(*theme);
    liquid_glass_css_variables_with_prefix(&expanded, "--te-lg-expanded")
}

fn liquid_glass_css_variables_with_prefix(
    theme: &LiquidGlassTheme,
    prefix: &str,
) -> IndexMap<String, String> {
    let mut vars = IndexMap::new();
    vars.insert(
        format!("{prefix}-displacement"),
        format_js_num(theme.displacement_scale),
    );
    vars.insert(
        format!("{prefix}-blur"),
        format!("{}px", format_js_num(theme.blur_amount)),
    );
    vars.insert(
        format!("{prefix}-saturate"),
        format!("{}%", format_js_num(theme.saturation)),
    );
    vars.insert(
        format!("{prefix}-aberration"),
        format_js_num(theme.aberration_intensity),
    );
    vars.insert(
        format!("{prefix}-elasticity"),
        format_js_num(theme.elasticity),
    );
    vars.insert(
        format!("{prefix}-specular"),
        format!("{:.3}", theme.specular_opacity / 100.0),
    );
    vars.insert(
        format!("{prefix}-tint"),
        format!("{:.3}", theme.tint_opacity / 100.0),
    );
    vars
}

/// Signed distance to a centered rounded rectangle (`roundedRectSDF` in `liquidGlassDisplacement.ts`).
pub fn rounded_rect_sdf(x: f64, y: f64, half_width: f64, half_height: f64, radius: f64) -> f64 {
    let qx = x.abs() - half_width + radius;
    let qy = y.abs() - half_height + radius;
    qx.max(qy).min(0.0) + qx.max(0.0).hypot(qy.max(0.0)) - radius
}

/// Clear interior fraction at normalized rim depth `t` (`liquidRel` in `liquidGlassDisplacement.ts`).
pub fn liquid_rel(t: f64) -> f64 {
    let normalized = (1.0 - t).clamp(0.0, 1.0).powf(1.75);
    1.0 - (1.0 - (1.0 - normalized).powf(1.25)).powf(2.0)
}

/// Physical filter scale derived from surface corner radius and user strength (`displacementScaleForRadius`).
pub fn displacement_scale_for_radius(radius: f64, strength: f64) -> f64 {
    if !radius.is_finite() || !strength.is_finite() {
        return 0.0;
    }
    radius.max(0.0) * 2.0 * strength.max(0.0)
}

// ---------------------------------------------------------------------------
// App Background, Card Appearance & Materials (`src/shared/appAppearance.ts`, `materials.ts`)
// ---------------------------------------------------------------------------

/// Four independent app surfaces supporting custom wallpaper/color overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppBackgroundPage {
    Local,
    Settings,
    Streaming,
    Player,
}

impl AppBackgroundPage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Settings => "settings",
            Self::Streaming => "streaming",
            Self::Player => "player",
        }
    }
}

pub const BACKGROUND_PAGES: &[AppBackgroundPage] = &[
    AppBackgroundPage::Local,
    AppBackgroundPage::Settings,
    AppBackgroundPage::Streaming,
    AppBackgroundPage::Player,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppBackgroundKind {
    Theme,
    #[default]
    Color,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundTextTone {
    #[default]
    Theme,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppBackgroundEffect {
    /// Nova wallpaper opacity, in percent. Classic themes keep their own effects.
    pub opacity: f64,
    pub blur: f64,
    pub brightness: f64,
    pub dim: f64,
    pub scale: f64,
    pub position_x: f64,
    pub position_y: f64,
    pub text_tone: BackgroundTextTone,
}

impl Default for AppBackgroundEffect {
    fn default() -> Self {
        Self {
            opacity: 92.0,
            blur: 0.0,
            brightness: 100.0,
            dim: 0.0,
            scale: 1.0,
            position_x: 50.0,
            position_y: 50.0,
            text_tone: BackgroundTextTone::Theme,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AppBackgroundImagePalette {
    pub image: String,
    pub average: String,
    pub accent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ToneEffectPair {
    pub light: AppBackgroundEffect,
    pub dark: AppBackgroundEffect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppBackgroundColorPair {
    pub light: String,
    pub dark: String,
    pub kind: AppBackgroundKind,
    pub image: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_palette: Option<AppBackgroundImagePalette>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customized: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<ToneEffectPair>,
}

impl Default for AppBackgroundColorPair {
    fn default() -> Self {
        Self::default_for(None)
    }
}

impl AppBackgroundColorPair {
    /// Returns default pair for `"global"` (`None`) or a specific page.
    pub fn default_for(page: Option<AppBackgroundPage>) -> Self {
        let light = match page {
            None | Some(AppBackgroundPage::Settings) => "#f4f4f7",
            Some(AppBackgroundPage::Local) => "#ffffff",
            Some(AppBackgroundPage::Streaming) => "#fafbfe",
            Some(AppBackgroundPage::Player) => "#080e17",
        };
        Self {
            light: light.into(),
            dark: "#17181a".into(),
            kind: AppBackgroundKind::Color,
            image: String::new(),
            image_palette: None,
            customized: Some(false),
            effects: Some(ToneEffectPair::default()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppBackgroundPageOverride {
    #[serde(flatten)]
    pub base: AppBackgroundColorPair,
    pub inherit: bool,
}

impl Default for AppBackgroundPageOverride {
    fn default() -> Self {
        Self {
            base: AppBackgroundColorPair::default_for(None),
            inherit: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppBackgroundSettings {
    pub global: AppBackgroundColorPair,
    pub pages: IndexMap<AppBackgroundPage, AppBackgroundPageOverride>,
}

impl Default for AppBackgroundSettings {
    fn default() -> Self {
        let mut pages = IndexMap::new();
        for &page in BACKGROUND_PAGES {
            pages.insert(
                page,
                AppBackgroundPageOverride {
                    base: AppBackgroundColorPair::default_for(Some(page)),
                    inherit: true,
                },
            );
        }
        Self {
            global: AppBackgroundColorPair::default_for(None),
            pages,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CardShadowStrength {
    None,
    Subtle,
    #[default]
    Medium,
    Strong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CardHoverEffect {
    None,
    #[default]
    Lift,
    Zoom,
    Glow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CardAppearanceTheme {
    pub blur_radius: f64,
    pub blur_saturation: f64,
    pub background_color: String,
    pub background_opacity: f64,
    pub border_color: String,
    pub border_opacity: f64,
    pub border_width: f64,
    pub border_radius: f64,
    pub shadow_strength: CardShadowStrength,
    pub hover_effect: CardHoverEffect,
    pub glass_highlight: bool,
}

impl Default for CardAppearanceTheme {
    fn default() -> Self {
        Self::default_for(AppearanceLayerTone::Light)
    }
}

impl CardAppearanceTheme {
    pub fn default_for(tone: AppearanceLayerTone) -> Self {
        Self {
            blur_radius: 20.0,
            blur_saturation: 150.0,
            background_color: match tone {
                AppearanceLayerTone::Dark => "#181818".into(),
                AppearanceLayerTone::Light => "#ffffff".into(),
            },
            background_opacity: 100.0,
            border_color: match tone {
                AppearanceLayerTone::Dark => "#ffffff".into(),
                AppearanceLayerTone::Light => "#0f172a".into(),
            },
            border_opacity: match tone {
                AppearanceLayerTone::Dark => 10.0,
                AppearanceLayerTone::Light => 8.0,
            },
            border_width: 1.0,
            border_radius: 16.0,
            shadow_strength: CardShadowStrength::Medium,
            hover_effect: CardHoverEffect::Lift,
            glass_highlight: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundEffectTheme {
    pub blur: f64,
    pub brightness: f64,
    pub dim: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LegacyBackgroundEffectSettings {
    pub enabled: bool,
    pub light: BackgroundEffectTheme,
    pub dark: BackgroundEffectTheme,
}

impl Default for LegacyBackgroundEffectSettings {
    fn default() -> Self {
        let theme = BackgroundEffectTheme {
            blur: 0.0,
            brightness: 100.0,
            dim: 0.0,
        };
        Self {
            enabled: false,
            light: theme,
            dark: theme,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CardAppearanceSettings {
    pub enabled: bool,
    pub light: CardAppearanceTheme,
    pub dark: CardAppearanceTheme,
    pub background: LegacyBackgroundEffectSettings,
}

impl Default for CardAppearanceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            light: CardAppearanceTheme::default_for(AppearanceLayerTone::Light),
            dark: CardAppearanceTheme::default_for(AppearanceLayerTone::Dark),
            background: LegacyBackgroundEffectSettings::default(),
        }
    }
}

/// Optional page-level appearance payload embedded inside `StructuredPluginThemeV3`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceDraft {
    pub app_background: AppBackgroundSettings,
    pub card_appearance: CardAppearanceSettings,
    pub surface_material: SurfaceMaterial,
    pub liquid_glass: LiquidGlassSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance_layers: Option<AppearanceLayersSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_pages: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_bar: Option<serde_json::Value>,
}

/// Quick preset modes selectable in Appearance settings (`applyAppearancePreset`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppearancePreset {
    Theme,
    Transparent,
    Frosted,
    LiquidGlass,
}

/// Applies `applyAppearancePreset` rules onto an `AppearanceDraft`.
pub fn apply_appearance_preset(
    draft: &AppearanceDraft,
    preset: AppearancePreset,
) -> AppearanceDraft {
    let mut result = draft.clone();
    result.surface_material = match preset {
        AppearancePreset::Transparent => SurfaceMaterial::Transparent,
        AppearancePreset::LiquidGlass => SurfaceMaterial::LiquidGlass,
        AppearancePreset::Theme | AppearancePreset::Frosted => SurfaceMaterial::Standard,
    };
    if matches!(preset, AppearancePreset::Theme | AppearancePreset::Frosted) {
        result.card_appearance.enabled = preset == AppearancePreset::Frosted;
        result.liquid_glass.navigation_enabled = false;
        result.liquid_glass.full_navigation_enabled = false;
        result.liquid_glass.titlebar_enabled = false;
        result.liquid_glass.playbar_enabled = false;
        result.liquid_glass.settings_navigation_enabled = false;
        result.liquid_glass.home_cards.enabled = false;
        result.liquid_glass.coverage = LiquidGlassCoverage::Functional;
    }
    if preset == AppearancePreset::Frosted {
        if result.card_appearance.light
            == CardAppearanceTheme::default_for(AppearanceLayerTone::Light)
        {
            result.card_appearance.light.background_opacity = 60.0;
        }
        if result.card_appearance.dark
            == CardAppearanceTheme::default_for(AppearanceLayerTone::Dark)
        {
            result.card_appearance.dark.background_opacity = 60.0;
        }
    }
    result
}

/// Quantizes background blur to cached display tiers `0 | 8 | 20` (`backgroundBlurTier`).
pub fn background_blur_tier(blur_px: f64) -> u8 {
    let value = if blur_px.is_finite() { blur_px } else { 0.0 };
    if value >= 20.0 {
        20
    } else if value >= 8.0 {
        8
    } else {
        0
    }
}

/// Appends `?display=v1[&blur=8|20]` to `background://...` URLs using `url::Url`.
pub fn background_display_url(source: &str, blur_px: f64) -> String {
    if !source.starts_with("background://") {
        return source.to_string();
    }
    let Ok(mut parsed) = Url::parse(source) else {
        return source.to_string();
    };
    let tier = background_blur_tier(blur_px);
    {
        let existing_pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| k != "display" && k != "blur")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let mut qp = parsed.query_pairs_mut();
        qp.clear();
        for (k, v) in existing_pairs {
            qp.append_pair(&k, &v);
        }
        qp.append_pair("display", "v1");
        if tier > 0 {
            qp.append_pair("blur", &tier.to_string());
        }
    }
    parsed.to_string()
}

pub fn has_background_image(background: &AppBackgroundColorPair) -> bool {
    background.kind == AppBackgroundKind::Image
        && (is_background_scheme_ref(&background.image) || is_theme_image_source(&background.image))
}

/// Effective background for a target page (`resolveBackground`).
pub fn resolve_background(
    settings: &AppBackgroundSettings,
    page: AppBackgroundPage,
) -> &AppBackgroundColorPair {
    match settings.pages.get(&page) {
        Some(override_cfg) if !override_cfg.inherit => &override_cfg.base,
        _ => &settings.global,
    }
}

/// Resolved background decision shared by renderer and theme editor (`resolveBackgroundAppearance`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBackgroundAppearance {
    pub background: AppBackgroundColorPair,
    pub effect: AppBackgroundEffect,
    pub has_image: bool,
    pub color_override: bool,
    pub image_override: bool,
    pub custom_background: bool,
}

/// Computes ownership and effective effects for `"app"` (`None`) or a specific page.
pub fn resolve_background_appearance(
    settings: &AppBackgroundSettings,
    page: Option<AppBackgroundPage>,
    tone: AppearanceLayerTone,
) -> ResolvedBackgroundAppearance {
    let background = match page {
        None => &settings.global,
        Some(p) => resolve_background(settings, p),
    }
    .clone();
    let has_img = has_background_image(&background);
    let independent = page
        .and_then(|p| settings.pages.get(&p))
        .is_some_and(|ov| !ov.inherit);
    let explicit_color = background.kind == AppBackgroundKind::Color
        && (background.customized == Some(true) || independent);
    let custom_background = explicit_color || has_img;
    let effect = if custom_background {
        effective_background_effect(&background, tone)
    } else {
        AppBackgroundEffect::default()
    };
    ResolvedBackgroundAppearance {
        background,
        effect,
        has_image: has_img,
        color_override: custom_background,
        image_override: custom_background,
        custom_background,
    }
}

/// Computed foreground/control palette over a wallpaper (`ResolvedBackgroundPalette`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBackgroundPalette {
    pub text_tone: AppearanceLayerTone,
    pub text: String,
    pub muted: String,
    pub background: String,
    pub control_background: String,
    pub control_hover: String,
    pub control_active: String,
    pub control_foreground: String,
    pub control_muted: String,
    pub control_border: String,
    pub reading_text: String,
    pub reading_muted: String,
    pub accent: String,
    pub on_accent: String,
}

/// Re-evaluates wallpaper ink & surface palette under current brightness/dimming (`resolveBackgroundPalette`).
pub fn resolve_background_palette(
    background: &AppBackgroundColorPair,
    tone: AppearanceLayerTone,
) -> Option<ResolvedBackgroundPalette> {
    if background.kind != AppBackgroundKind::Image {
        return None;
    }
    let palette = background.image_palette.as_ref()?;
    if palette.image != background.image
        || !is_theme_image_source(&background.image)
        || !is_strict_six_hex(&palette.average)
        || !is_strict_six_hex(&palette.accent)
    {
        return None;
    }
    let effect = effective_background_effect(background, tone);
    let base_color = match tone {
        AppearanceLayerTone::Dark => normalize_strict_six_hex(Some(&background.dark), "#17181a"),
        AppearanceLayerTone::Light => normalize_strict_six_hex(Some(&background.light), "#f4f4f7"),
    };
    let composited = mix_six_hex(
        &base_color,
        &palette.average,
        palette.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
    );
    let sampled_bg = adjust_brightness_dim(&composited, effect.brightness, effect.dim);

    let light_ink = "#f4f7fb";
    let dark_ink = "#1a202c";
    let light_ratio = theme_contrast_ratio(light_ink, &sampled_bg, "#ffffff").unwrap_or(0.0);
    let dark_ratio = theme_contrast_ratio(dark_ink, &sampled_bg, "#ffffff").unwrap_or(0.0);
    let auto_tone = if light_ratio > dark_ratio {
        AppearanceLayerTone::Light
    } else {
        AppearanceLayerTone::Dark
    };
    let text_tone = match effect.text_tone {
        BackgroundTextTone::Theme => auto_tone,
        BackgroundTextTone::Light => AppearanceLayerTone::Light,
        BackgroundTextTone::Dark => AppearanceLayerTone::Dark,
    };
    let preferred_text = if text_tone == AppearanceLayerTone::Light {
        light_ink
    } else {
        dark_ink
    };
    let text = if effect.text_tone == BackgroundTextTone::Theme {
        ensure_theme_text_contrast(preferred_text, &sampled_bg, 4.5, "#ffffff")
    } else {
        preferred_text.to_string()
    };
    let preferred_muted = if text_tone == AppearanceLayerTone::Light {
        "#c4cbd5"
    } else {
        "#4b5563"
    };
    let muted = if effect.text_tone == BackgroundTextTone::Theme {
        ensure_theme_text_contrast(preferred_muted, &sampled_bg, 4.5, "#ffffff")
    } else {
        preferred_muted.to_string()
    };

    let control_bg_base = match tone {
        AppearanceLayerTone::Dark => "#1c1d20",
        AppearanceLayerTone::Light => "#f4f5f7",
    };
    let control_bg = mix_six_hex(control_bg_base, &palette.accent, 0.035);
    let control_fg = ensure_theme_text_contrast(
        if tone == AppearanceLayerTone::Dark {
            light_ink
        } else {
            dark_ink
        },
        &control_bg,
        4.5,
        "#ffffff",
    );
    let accent = ensure_theme_text_contrast(&palette.accent, &control_bg, 3.0, "#ffffff");
    let reading_limit = mix_six_hex(
        if tone == AppearanceLayerTone::Dark {
            "#ffffff"
        } else {
            "#000000"
        },
        &control_bg,
        MIN_READING_FADE,
    );

    Some(ResolvedBackgroundPalette {
        text_tone,
        text,
        muted,
        background: sampled_bg,
        control_background: control_bg.clone(),
        control_hover: mix_six_hex(&control_bg, &control_fg, 0.08),
        control_active: mix_six_hex(&control_bg, &control_fg, 0.14),
        control_muted: ensure_theme_text_contrast(
            if tone == AppearanceLayerTone::Dark {
                "#c4cbd5"
            } else {
                "#4b5563"
            },
            &control_bg,
            4.5,
            "#ffffff",
        ),
        control_border: mix_six_hex(&control_bg, &control_fg, 0.2),
        reading_text: ensure_theme_text_contrast(&control_fg, &reading_limit, 4.5, "#ffffff"),
        reading_muted: ensure_theme_text_contrast(
            if tone == AppearanceLayerTone::Dark {
                "#c4cbd5"
            } else {
                "#4b5563"
            },
            &reading_limit,
            4.5,
            "#ffffff",
        ),
        control_foreground: control_fg,
        on_accent: ensure_theme_text_contrast("#ffffff", &accent, 4.5, "#ffffff"),
        accent,
    })
}

/// Emits `--appearance-*` CSS custom properties for `backgroundCssVariables`.
pub fn background_css_variables(
    background: &AppBackgroundColorPair,
    tone: AppearanceLayerTone,
) -> IndexMap<String, String> {
    let effect = effective_background_effect(background, tone);
    let palette = resolve_background_palette(background, tone);
    let text_light = match effect.text_tone {
        BackgroundTextTone::Theme => tone == AppearanceLayerTone::Dark,
        BackgroundTextTone::Light => true,
        BackgroundTextTone::Dark => false,
    };
    let color = match tone {
        AppearanceLayerTone::Light => &background.light,
        AppearanceLayerTone::Dark => &background.dark,
    };

    let mut vars = IndexMap::new();
    vars.insert("--appearance-color".into(), color.clone());
    vars.insert(
        "--appearance-image".into(),
        if has_background_image(background) {
            let safe_url: String = background_display_url(&background.image, effect.blur)
                .chars()
                .filter(|c| !matches!(c, '"' | '\\' | '\n' | '\r'))
                .collect();
            format!("url(\"{safe_url}\")")
        } else {
            "none".into()
        },
    );
    vars.insert(
        "--appearance-blur".into(),
        format!("{}px", format_js_num(effect.blur)),
    );
    vars.insert(
        "--appearance-brightness".into(),
        format!("{}%", format_js_num(effect.brightness)),
    );
    vars.insert("--appearance-dim".into(), format_js_num(effect.dim / 100.0));
    vars.insert("--appearance-scale".into(), format_js_num(effect.scale));
    vars.insert(
        "--appearance-position".into(),
        format!(
            "{}% {}%",
            format_js_num(effect.position_x),
            format_js_num(effect.position_y)
        ),
    );
    vars.insert(
        "--appearance-text".into(),
        palette
            .as_ref()
            .map(|p| p.text.clone())
            .unwrap_or_else(|| if text_light { "#f4f7fb" } else { "#1a202c" }.into()),
    );
    vars.insert(
        "--appearance-muted".into(),
        palette
            .as_ref()
            .map(|p| p.muted.clone())
            .unwrap_or_else(|| if text_light { "#c4cbd5" } else { "#4b5563" }.into()),
    );
    if let Some(p) = palette {
        vars.insert("--appearance-control-surface".into(), p.control_background);
        vars.insert("--appearance-control-hover".into(), p.control_hover);
        vars.insert("--appearance-control-active".into(), p.control_active);
        vars.insert("--appearance-control-text".into(), p.control_foreground);
        vars.insert("--appearance-control-muted".into(), p.control_muted);
        vars.insert("--appearance-control-border".into(), p.control_border);
        vars.insert("--appearance-control-accent".into(), p.accent);
        vars.insert("--appearance-control-on-accent".into(), p.on_accent);
        vars.insert("--appearance-reading-text".into(), p.reading_text);
        vars.insert("--appearance-reading-muted".into(), p.reading_muted);
    }
    vars
}

/// Emits `--te-card-*` CSS custom properties (`cardCssVariables`).
pub fn card_css_variables(card: &CardAppearanceTheme) -> IndexMap<String, String> {
    let color_alpha = |hex_str: &str, opacity_pct: f64| -> String {
        let base = normalize_strict_six_hex(Some(hex_str), "#ffffff");
        let alpha = (opacity_pct * 2.55).round().clamp(0.0, 255.0) as u8;
        format!("{base}{alpha:02x}")
    };
    let shadow = match card.shadow_strength {
        CardShadowStrength::None => "0 0 0 transparent",
        CardShadowStrength::Subtle => "0 4px 16px #00000012",
        CardShadowStrength::Medium => "0 12px 32px #00000024",
        CardShadowStrength::Strong => "0 20px 48px #00000040",
    };
    let mut vars = IndexMap::new();
    vars.insert(
        "--te-card-blur".into(),
        format!("{}px", format_js_num(card.blur_radius)),
    );
    vars.insert(
        "--te-card-saturate".into(),
        format!("{}%", format_js_num(card.blur_saturation)),
    );
    vars.insert(
        "--te-card-bg".into(),
        color_alpha(&card.background_color, card.background_opacity),
    );
    vars.insert("--te-card-bg-solid".into(), card.background_color.clone());
    vars.insert(
        "--te-card-border".into(),
        color_alpha(&card.border_color, card.border_opacity),
    );
    vars.insert(
        "--te-card-border-width".into(),
        format!("{}px", format_js_num(card.border_width)),
    );
    vars.insert(
        "--te-card-radius".into(),
        format!("{}px", format_js_num(card.border_radius)),
    );
    vars.insert("--te-card-shadow".into(), shadow.into());
    vars.insert(
        "--te-card-hover-transform".into(),
        match card.hover_effect {
            CardHoverEffect::Lift => "translateY(-4px)",
            CardHoverEffect::Zoom => "scale(1.02)",
            CardHoverEffect::None | CardHoverEffect::Glow => "none",
        }
        .into(),
    );
    vars.insert(
        "--te-card-hover-shadow".into(),
        if card.hover_effect == CardHoverEffect::Glow {
            format!("{shadow}, 0 0 24px rgba(var(--te-primary-rgb), .24)")
        } else {
            shadow.into()
        },
    );
    vars.insert(
        "--te-card-glass-highlight".into(),
        if card.glass_highlight {
            "inset 0 1px 0 #ffffff25"
        } else {
            "0 0 0 transparent"
        }
        .into(),
    );
    vars
}

/// Host material roles (`src/shared/materials.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialRole {
    Canvas,
    Content,
    Navigation,
    Titlebar,
    Panel,
    Popover,
    Dialog,
    Transport,
    Control,
}

impl MaterialRole {
    pub const fn supports_optical(self) -> bool {
        matches!(self, Self::Navigation | Self::Titlebar | Self::Transport)
    }

    pub const fn supports_transparent(self) -> bool {
        matches!(
            self,
            Self::Canvas | Self::Content | Self::Navigation | Self::Titlebar | Self::Transport
        )
    }
}

/// Permission context for `resolve_material_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MaterialContext {
    pub mode: SurfaceMaterial,
    pub blur_disabled: bool,
    pub reduced_effects: bool,
    pub reduced_transparency: bool,
    pub increased_contrast: bool,
    pub forced_colors: bool,
    pub immersive: bool,
    pub flat_transport: bool,
}

/// Single permission decision for optical refraction and readability (`resolveMaterialMode`).
pub const fn resolve_material_mode(
    role: MaterialRole,
    context: MaterialContext,
) -> SurfaceMaterial {
    if context.forced_colors
        || context.increased_contrast
        || context.reduced_transparency
        || context.blur_disabled
        || context.reduced_effects
    {
        return SurfaceMaterial::Standard;
    }
    if context.immersive && matches!(role, MaterialRole::Titlebar | MaterialRole::Transport) {
        return SurfaceMaterial::Transparent;
    }
    if context.flat_transport && matches!(role, MaterialRole::Transport) {
        return SurfaceMaterial::Standard;
    }
    match context.mode {
        SurfaceMaterial::Transparent => {
            if role.supports_transparent() {
                SurfaceMaterial::Transparent
            } else {
                SurfaceMaterial::Standard
            }
        }
        SurfaceMaterial::LiquidGlass => {
            if role.supports_optical() {
                SurfaceMaterial::LiquidGlass
            } else {
                SurfaceMaterial::Standard
            }
        }
        SurfaceMaterial::Standard => SurfaceMaterial::Standard,
    }
}

/// Reading page wallpaper quieting blur/fade treatment (`readingMaterialTreatment`).
pub fn reading_material_treatment(mode: &str) -> (u8, f64) {
    match mode {
        "liquidGlass" => (28, 0.68),
        "frosted" => (20, 0.7),
        "transparent" => (24, MIN_READING_FADE),
        _ => (12, 0.8),
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn effective_background_effect(
    background: &AppBackgroundColorPair,
    tone: AppearanceLayerTone,
) -> AppBackgroundEffect {
    let configured = background
        .effects
        .as_ref()
        .map(|e| match tone {
            AppearanceLayerTone::Light => e.light,
            AppearanceLayerTone::Dark => e.dark,
        })
        .unwrap_or_default();
    if has_background_image(background) {
        configured
    } else {
        AppBackgroundEffect {
            text_tone: configured.text_tone,
            ..AppBackgroundEffect::default()
        }
    }
}

fn is_background_scheme_ref(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("background://") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_strict_six_hex(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn normalize_strict_six_hex(raw: Option<&str>, fallback: &str) -> String {
    match raw {
        Some(s) if is_strict_six_hex(s) => s.to_ascii_lowercase(),
        _ => fallback.to_string(),
    }
}

fn clamp_bounded(raw: Option<&serde_json::Value>, min: f64, max: f64, fallback: f64) -> f64 {
    match raw.and_then(|v| v.as_f64()) {
        Some(v) if v.is_finite() => v.clamp(min, max),
        _ => fallback,
    }
}

fn format_js_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn hex_to_rgb_u8(hex: &str) -> [f64; 3] {
    let r = u8::from_str_radix(&hex[1..3], 16).unwrap_or(0);
    let g = u8::from_str_radix(&hex[3..5], 16).unwrap_or(0);
    let b = u8::from_str_radix(&hex[5..7], 16).unwrap_or(0);
    [f64::from(r), f64::from(g), f64::from(b)]
}

fn rgb_f64_to_hex(rgb: [f64; 3]) -> String {
    let r = rgb[0].round().clamp(0.0, 255.0) as u8;
    let g = rgb[1].round().clamp(0.0, 255.0) as u8;
    let b = rgb[2].round().clamp(0.0, 255.0) as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn mix_six_hex(base: &str, tint: &str, amount: f64) -> String {
    let a = hex_to_rgb_u8(base);
    let b = hex_to_rgb_u8(tint);
    rgb_f64_to_hex([
        a[0] * (1.0 - amount) + b[0] * amount,
        a[1] * (1.0 - amount) + b[1] * amount,
        a[2] * (1.0 - amount) + b[2] * amount,
    ])
}

fn adjust_brightness_dim(hex: &str, brightness: f64, dim: f64) -> String {
    let rgb = hex_to_rgb_u8(hex);
    let dim_factor = 1.0 - dim / 100.0;
    rgb_f64_to_hex([
        (rgb[0] * brightness / 100.0).min(255.0) * dim_factor,
        (rgb[1] * brightness / 100.0).min(255.0) * dim_factor,
        (rgb[2] * brightness / 100.0).min(255.0) * dim_factor,
    ])
}

// ---------------------------------------------------------------------------
// Typed Normalizers, Palette Extraction & Transparent Recipe
// ---------------------------------------------------------------------------

fn clamp_f64(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// Clamps and enforces functional coverage policy on a typed `LiquidGlassSettings`.
pub fn clamp_liquid_glass_settings(mut settings: LiquidGlassSettings) -> LiquidGlassSettings {
    let clamp_theme = |t: LiquidGlassTheme, def: LiquidGlassTheme| LiquidGlassTheme {
        displacement_scale: clamp_f64(
            t.displacement_scale,
            LIQUID_GLASS_BOUNDS.displacement_scale.min,
            LIQUID_GLASS_BOUNDS.displacement_scale.max,
            def.displacement_scale,
        ),
        blur_amount: clamp_f64(
            t.blur_amount,
            LIQUID_GLASS_BOUNDS.blur_amount.min,
            LIQUID_GLASS_BOUNDS.blur_amount.max,
            def.blur_amount,
        ),
        saturation: clamp_f64(
            t.saturation,
            LIQUID_GLASS_BOUNDS.saturation.min,
            LIQUID_GLASS_BOUNDS.saturation.max,
            def.saturation,
        ),
        aberration_intensity: clamp_f64(
            t.aberration_intensity,
            LIQUID_GLASS_BOUNDS.aberration_intensity.min,
            LIQUID_GLASS_BOUNDS.aberration_intensity.max,
            def.aberration_intensity,
        ),
        elasticity: clamp_f64(
            t.elasticity,
            LIQUID_GLASS_BOUNDS.elasticity.min,
            LIQUID_GLASS_BOUNDS.elasticity.max,
            def.elasticity,
        ),
        specular_opacity: clamp_f64(
            t.specular_opacity,
            LIQUID_GLASS_BOUNDS.specular_opacity.min,
            LIQUID_GLASS_BOUNDS.specular_opacity.max,
            def.specular_opacity,
        ),
        tint_opacity: clamp_f64(
            t.tint_opacity,
            LIQUID_GLASS_BOUNDS.tint_opacity.min,
            LIQUID_GLASS_BOUNDS.tint_opacity.max,
            def.tint_opacity,
        ),
    };
    settings.light = clamp_theme(settings.light, DEFAULT_LIQUID_GLASS_LIGHT);
    settings.dark = clamp_theme(settings.dark, DEFAULT_LIQUID_GLASS_DARK);
    settings.home_cards.light = clamp_theme(settings.home_cards.light, DEFAULT_LIQUID_GLASS_LIGHT);
    settings.home_cards.dark = clamp_theme(settings.home_cards.dark, DEFAULT_LIQUID_GLASS_DARK);
    functional_liquid_glass_settings(settings)
}

/// Normalizes a typed `AppBackgroundEffect` (`blur 0..=30`, `dim 0..=80`, `brightness 50..=120`, `scale 1..=3`, `position 0..=100`).
pub fn normalize_background_effect(effect: AppBackgroundEffect) -> AppBackgroundEffect {
    AppBackgroundEffect {
        opacity: clamp_f64(effect.opacity, 0.0, 100.0, AppBackgroundEffect::default().opacity),
        blur: clamp_f64(effect.blur, 0.0, 30.0, 0.0),
        brightness: clamp_f64(effect.brightness, 50.0, 120.0, 100.0),
        dim: clamp_f64(effect.dim, 0.0, 80.0, 0.0),
        scale: clamp_f64(effect.scale, 1.0, 3.0, 1.0),
        position_x: clamp_f64(effect.position_x, 0.0, 100.0, 50.0),
        position_y: clamp_f64(effect.position_y, 0.0, 100.0, 50.0),
        text_tone: effect.text_tone,
    }
}

fn normalize_background_pair(
    pair: &AppBackgroundColorPair,
    page: Option<AppBackgroundPage>,
) -> AppBackgroundColorPair {
    let defaults = AppBackgroundColorPair::default_for(page);
    let light = normalize_strict_six_hex(Some(pair.light.trim()), &defaults.light);
    let dark = normalize_strict_six_hex(Some(pair.dark.trim()), &defaults.dark);
    let image = if is_background_scheme_ref(&pair.image) || is_theme_image_source(&pair.image) {
        pair.image.clone()
    } else {
        String::new()
    };
    let image_palette = pair.image_palette.as_ref().and_then(|p| {
        if !image.is_empty()
            && p.image == image
            && is_strict_six_hex(&p.average)
            && is_strict_six_hex(&p.accent)
        {
            Some(AppBackgroundImagePalette {
                image: image.clone(),
                average: p.average.to_ascii_lowercase(),
                accent: p.accent.to_ascii_lowercase(),
                opacity: Some(clamp_f64(p.opacity.unwrap_or(1.0), 0.0, 1.0, 1.0)),
            })
        } else {
            None
        }
    });
    let effects = pair
        .effects
        .as_ref()
        .map(|e| ToneEffectPair {
            light: normalize_background_effect(e.light),
            dark: normalize_background_effect(e.dark),
        })
        .unwrap_or_default();
    let customized = pair.kind != AppBackgroundKind::Theme
        && (pair.customized == Some(true) || light != defaults.light || dark != defaults.dark);
    AppBackgroundColorPair {
        light,
        dark,
        kind: pair.kind,
        image,
        image_palette,
        customized: Some(customized),
        effects: Some(effects),
    }
}

/// Normalizes a typed `AppBackgroundSettings`, ensuring all 4 page entries exist and values are bounded.
pub fn normalize_app_background_settings(raw: &AppBackgroundSettings) -> AppBackgroundSettings {
    let global = normalize_background_pair(&raw.global, None);
    let mut pages = IndexMap::new();
    for &page in BACKGROUND_PAGES {
        let ov = raw.pages.get(&page);
        pages.insert(
            page,
            AppBackgroundPageOverride {
                base: ov
                    .map(|p| normalize_background_pair(&p.base, Some(page)))
                    .unwrap_or_else(|| AppBackgroundColorPair::default_for(Some(page))),
                inherit: ov.is_none_or(|p| p.inherit),
            },
        );
    }
    AppBackgroundSettings { global, pages }
}

/// Normalizes a typed `CardAppearanceSettings`.
pub fn normalize_card_appearance_settings(raw: &CardAppearanceSettings) -> CardAppearanceSettings {
    let norm_theme = |t: &CardAppearanceTheme, tone: AppearanceLayerTone| {
        let def = CardAppearanceTheme::default_for(tone);
        CardAppearanceTheme {
            blur_radius: clamp_f64(t.blur_radius, 0.0, 40.0, def.blur_radius),
            blur_saturation: clamp_f64(t.blur_saturation, 80.0, 180.0, def.blur_saturation),
            background_color: normalize_strict_six_hex(
                Some(t.background_color.trim()),
                &def.background_color,
            ),
            background_opacity: clamp_f64(
                t.background_opacity,
                0.0,
                100.0,
                def.background_opacity,
            ),
            border_color: normalize_strict_six_hex(Some(t.border_color.trim()), &def.border_color),
            border_opacity: clamp_f64(t.border_opacity, 0.0, 100.0, def.border_opacity),
            border_width: clamp_f64(t.border_width, 0.0, 3.0, def.border_width),
            border_radius: clamp_f64(t.border_radius, 0.0, 24.0, def.border_radius),
            shadow_strength: t.shadow_strength,
            hover_effect: t.hover_effect,
            glass_highlight: t.glass_highlight,
        }
    };
    let norm_bg_theme = |t: BackgroundEffectTheme| BackgroundEffectTheme {
        blur: clamp_f64(t.blur, 0.0, 30.0, 0.0),
        brightness: clamp_f64(t.brightness, 50.0, 120.0, 100.0),
        dim: clamp_f64(t.dim, 0.0, 80.0, 0.0),
    };
    CardAppearanceSettings {
        enabled: raw.enabled,
        light: norm_theme(&raw.light, AppearanceLayerTone::Light),
        dark: norm_theme(&raw.dark, AppearanceLayerTone::Dark),
        background: LegacyBackgroundEffectSettings {
            enabled: raw.background.enabled,
            light: norm_bg_theme(raw.background.light),
            dark: norm_bg_theme(raw.background.dark),
        },
    }
}

/// Normalizes a typed `AppearanceLayersSettings`, ensuring all 7 scopes exist and bounds hold.
pub fn normalize_appearance_layers_settings(
    raw: &AppearanceLayersSettings,
) -> AppearanceLayersSettings {
    if let Ok(val) = serde_json::to_value(raw) {
        normalize_appearance_layers_json(&val)
    } else {
        default_appearance_layers()
    }
}

/// Extracts dominant average color, vibrant accent color, and average opacity from RGBA8 pixels,
/// matching `backgroundImagePaletteFromPixels` in `src/renderer/src/utils/backgroundImagePalette.ts`.
pub fn extract_image_palette_from_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    image: &str,
) -> Option<AppBackgroundImagePalette> {
    if width == 0 || height == 0 || image.trim().is_empty() {
        return None;
    }
    if !(is_background_scheme_ref(image)
        || is_theme_image_source(image)
        || image.starts_with("app-background://"))
    {
        return None;
    }
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.len() < expected_len {
        return None;
    }

    #[derive(Default, Clone, Copy)]
    struct Bucket {
        red: f64,
        green: f64,
        blue: f64,
        weight: f64,
    }

    let sample_w = width.min(48) as usize;
    let sample_h = height.min(48) as usize;
    let total_samples = sample_w * sample_h;

    let mut red = 0.0f64;
    let mut green = 0.0f64;
    let mut blue = 0.0f64;
    let mut total_alpha = 0.0f64;
    let mut buckets: IndexMap<u16, Bucket> = IndexMap::new();

    for sy in 0..sample_h {
        let y = if height <= 48 {
            sy
        } else {
            (sy * height as usize) / sample_h
        };
        for sx in 0..sample_w {
            let x = if width <= 48 {
                sx
            } else {
                (sx * width as usize) / sample_w
            };
            let idx = (y * width as usize + x) * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            let a = rgba[idx + 3];
            let alpha = f64::from(a) / 255.0;

            red += f64::from(r) * alpha;
            green += f64::from(g) * alpha;
            blue += f64::from(b) * alpha;
            total_alpha += alpha;

            let maximum = r.max(g).max(b);
            let minimum = r.min(g).min(b);
            if alpha < 0.04 || maximum - minimum < 20 || maximum < 24 || minimum > 240 {
                continue;
            }
            let key =
                (u16::from(r / 16) << 8) | (u16::from(g / 16) << 4) | u16::from(b / 16);
            let weight = alpha * (0.25 + (f64::from(maximum - minimum) / 255.0) * 0.75);
            let entry = buckets.entry(key).or_default();
            entry.red += f64::from(r) * weight;
            entry.green += f64::from(g) * weight;
            entry.blue += f64::from(b) * weight;
            entry.weight += weight;
        }
    }

    let average = if total_alpha > 0.0 {
        rgb_f64_to_hex([red / total_alpha, green / total_alpha, blue / total_alpha])
    } else {
        "#000000".to_string()
    };
    let dominant = buckets
        .values()
        .max_by(|a, b| a.weight.total_cmp(&b.weight))
        .copied();
    let accent = dominant
        .filter(|d| d.weight > 0.0)
        .map(|d| rgb_f64_to_hex([d.red / d.weight, d.green / d.weight, d.blue / d.weight]))
        .unwrap_or_else(|| average.clone());
    let opacity = ((total_alpha / total_samples as f64) * 10000.0).round() / 10000.0;

    Some(AppBackgroundImagePalette {
        image: image.to_string(),
        average,
        accent,
        opacity: Some(opacity),
    })
}

/// Recommended transparent-mode text tone & dim strength for a background image
/// (`recommendTransparentAppearance` in `src/renderer/src/utils/transparentAppearanceRecipe.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransparentAppearanceRecipe {
    pub text_tone: BackgroundTextTone,
    pub dim: f64,
}

fn srgb_luma_u8(r: u8, g: u8, b: u8) -> f64 {
    let linear = |ch: u8| -> f64 {
        let v = f64::from(ch) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    linear(r) * 0.2126 + linear(g) * 0.7152 + linear(b) * 0.0722
}

/// Analyzes an RGBA8 wallpaper across global + 4x4 spatial regions to recommend a WCAG-readable
/// text tone and dimming percentage (`0..=80` in steps of 5).
pub fn recommend_transparent_appearance(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> TransparentAppearanceRecipe {
    if width == 0
        || height == 0
        || rgba.len()
            < (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4)
    {
        return TransparentAppearanceRecipe {
            text_tone: BackgroundTextTone::Light,
            dim: 70.0,
        };
    }

    let sample_w = width.min(48) as usize;
    let sample_h = height.min(48) as usize;
    let mut samples: Vec<[u8; 3]> = Vec::with_capacity(sample_w * sample_h);
    let mut regions: [Vec<[u8; 3]>; 16] = Default::default();

    for sy in 0..sample_h {
        let y = if height <= 48 {
            sy
        } else {
            (sy * height as usize) / sample_h
        };
        let row = ((sy * 4) / sample_h).min(3);
        for sx in 0..sample_w {
            let x = if width <= 48 {
                sx
            } else {
                (sx * width as usize) / sample_w
            };
            let idx = (y * width as usize + x) * 4;
            if rgba[idx + 3] < 128 {
                continue;
            }
            let px = [rgba[idx], rgba[idx + 1], rgba[idx + 2]];
            samples.push(px);
            let col = ((sx * 4) / sample_w).min(3);
            regions[row * 4 + col].push(px);
        }
    }

    if samples.is_empty() {
        return TransparentAppearanceRecipe {
            text_tone: BackgroundTextTone::Light,
            dim: 70.0,
        };
    }

    let light_fg = [
        srgb_luma_u8(0xf4, 0xf7, 0xfb),
        srgb_luma_u8(0xc4, 0xcb, 0xd5),
    ];
    let dark_fg = [
        srgb_luma_u8(0x1a, 0x20, 0x2c),
        srgb_luma_u8(0x4b, 0x55, 0x63),
    ];

    let readable = |fg_lumas: [f64; 2], dim: f64| -> bool {
        let mult = 1.0 - dim / 100.0;
        let check_group = |group: &[[u8; 3]]| -> bool {
            if group.is_empty() {
                return true;
            }
            let required = (group.len() as f64 * 0.9).ceil() as usize;
            let mut count = 0usize;
            for &[r, g, b] in group {
                let bg = srgb_luma_u8(
                    (f64::from(r) * mult).round().clamp(0.0, 255.0) as u8,
                    (f64::from(g) * mult).round().clamp(0.0, 255.0) as u8,
                    (f64::from(b) * mult).round().clamp(0.0, 255.0) as u8,
                );
                if fg_lumas
                    .iter()
                    .all(|&fg| (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5)
                {
                    count += 1;
                }
            }
            count >= required
        };
        check_group(&samples) && regions.iter().all(|reg| check_group(reg))
    };

    if readable(dark_fg, 0.0) {
        return TransparentAppearanceRecipe {
            text_tone: BackgroundTextTone::Dark,
            dim: 0.0,
        };
    }
    for dim_step in (0..=80).step_by(5) {
        let dim = f64::from(dim_step);
        if readable(light_fg, dim) {
            return TransparentAppearanceRecipe {
                text_tone: BackgroundTextTone::Light,
                dim,
            };
        }
    }
    TransparentAppearanceRecipe {
        text_tone: BackgroundTextTone::Light,
        dim: 80.0,
    }
}
