//! GPUI global theme runtime (`ActiveThemeState`), 168-token resolver, 7 presets,
//! appearance layer resolver (`7 scopes x 2 tones`), and reactive cover-accent engine.

use gpui::{
    App, Background, BorrowAppContext as _, BoxShadow, Global, Hsla, LinearColorStop, Pixels, Rgba,
    SharedString, linear_color_stop, linear_gradient, point, px,
};
use indexmap::IndexMap;
use twilight_gpu_fx::{LiquidGlassPointerState, LiquidGlassSurfaceParams, MaterialTone};
use twilight_theme::{
    AppBackgroundPage, AppBackgroundSettings, AppFontRendering, AppearanceControlLayers,
    AppearanceEffectMotion, AppearanceLayerScope, AppearanceLayerTone, AppearanceLayersSettings,
    BuiltInThemePresetId, CardAppearanceSettings, CardAppearanceTheme, ComponentMaterialMode,
    LayerPlacement, LiquidGlassCoverage, LiquidGlassSettings, ResolvedBackgroundAppearance,
    ResolvedThemeRuntime, SkinFitMode, SkinFrameInsets, SurfaceMaterial, THEME_TOKEN_DEFINITIONS,
    ThemeIconFamily, ThemeIconSlot, ThemeMode, ThemePlayerBackdrop, ThemeProfileV2, ThemeSelection, ThemeShellLayout,
    ThemeTokenDefinition, ThemeTokenKind, ThemeTone, ThemeWindowInheritance, WorkshopCompiledTheme,
    WorkshopLayer, WorkshopSurface, app_font_css_variables, app_font_rendering_css_variables,
    card_css_variables, default_appearance_layers, normalize_app_font_family, parse_theme_rgb,
    resolve_app_font_stack, resolve_background_appearance, resolve_theme_icon_url,
    resolve_theme_modes, resolve_theme_runtime,
};

/// Default reference viewport width used when resolving viewport-relative CSS lengths (e.g. `18vw`).
pub const DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX: f32 = 1280.0;

/// Cubic bezier easing curve (`cubic-bezier(x1, y1, x2, y2)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Default for CubicBezier {
    fn default() -> Self {
        Self {
            x1: 0.4,
            y1: 0.0,
            x2: 0.2,
            y2: 1.0,
        }
    }
}

impl CubicBezier {
    /// Evaluates the cubic-bezier Y value at progress `t` in `[0.0, 1.0]`.
    pub fn sample(self, t: f32) -> f32 {
        let target_x = t.clamp(0.0, 1.0);
        if target_x <= 0.0 {
            return 0.0;
        }
        if target_x >= 1.0 {
            return 1.0;
        }
        // Binary search parameter u such that Bx(u) ≈ target_x.
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        let mut u = target_x;
        for _ in 0..14 {
            let x = Self::bezier(u, self.x1, self.x2);
            if (x - target_x).abs() < 1e-4 {
                break;
            }
            if x < target_x {
                lo = u;
            } else {
                hi = u;
            }
            u = 0.5 * (lo + hi);
        }
        Self::bezier(u, self.y1, self.y2).clamp(0.0, 1.0)
    }

    #[inline]
    fn bezier(u: f32, p1: f32, p2: f32) -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
    }
}

/// Single parsed CSS gradient color stop (`0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub color: Hsla,
    pub position: f32,
}

/// Parsed CSS `linear-gradient(...)` value with arbitrary stop count.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedGradient {
    /// CSS clockwise angle in degrees (`0deg` = to top, `180deg` = to bottom, `90deg` = to right).
    pub angle_deg: f32,
    pub stops: Vec<GradientStop>,
}

impl ResolvedGradient {
    /// Converts this gradient into a GPUI [`Background`] (using first and last stops).
    pub fn to_gpui_background(&self) -> Background {
        let first = self.stops.first().copied().unwrap_or(GradientStop {
            color: Hsla::transparent_black(),
            position: 0.0,
        });
        let last = self.stops.last().copied().unwrap_or(GradientStop {
            color: first.color,
            position: 1.0,
        });
        let start_stop: LinearColorStop = linear_color_stop(first.color, first.position);
        let end_stop: LinearColorStop = linear_color_stop(last.color, last.position);
        linear_gradient(self.angle_deg.rem_euclid(360.0), start_stop, end_stop)
    }

    /// Samples the multi-stop gradient linearly at normalized `t` in `[0.0, 1.0]`.
    pub fn sample(&self, t: f32) -> Hsla {
        if self.stops.is_empty() {
            return Hsla::transparent_black();
        }
        let u = t.clamp(0.0, 1.0);
        if u <= self.stops[0].position {
            return self.stops[0].color;
        }
        for pair in self.stops.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if u <= b.position {
                let span = (b.position - a.position).max(1e-6);
                let frac = ((u - a.position) / span).clamp(0.0, 1.0);
                return blend_hsla(a.color, b.color, frac);
            }
        }
        self.stops.last().expect("non-empty stops").color
    }
}

/// Parsed CSS filter chain (`blur(...) saturate(...) brightness(...)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedFilter {
    pub blur_px: f32,
    pub saturate: f32,
    pub brightness: f32,
}

impl Default for ResolvedFilter {
    fn default() -> Self {
        Self {
            blur_px: 0.0,
            saturate: 1.0,
            brightness: 1.0,
        }
    }
}

/// Typed value parsed from any of the 168 `--te-*` theme tokens.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedTokenValue {
    Color(Hsla),
    Length {
        raw: SharedString,
        px: f32,
    },
    Number {
        raw: SharedString,
        value: f32,
        is_percent: bool,
    },
    Font(Vec<SharedString>),
    Shadow(Vec<BoxShadow>),
    Gradient(ResolvedGradient),
    Filter(ResolvedFilter),
    Easing(CubicBezier),
    Raw(SharedString),
}

/// Complete typed cache of all 168 `--te-*` tokens resolved for the active theme/tone.
#[derive(Debug, Clone)]
pub struct ResolvedThemeTokens {
    pub tone: ThemeTone,
    by_id: IndexMap<&'static str, ResolvedTokenValue>,
    by_css_var: IndexMap<&'static str, &'static str>,
}

impl ResolvedThemeTokens {
    /// Parses every token defined in [`THEME_TOKEN_DEFINITIONS`] from resolved string values.
    pub fn from_runtime_tokens(tone: ThemeTone, tokens: &IndexMap<String, String>) -> Self {
        let mut by_id = IndexMap::with_capacity(THEME_TOKEN_DEFINITIONS.len());
        let mut by_css_var = IndexMap::with_capacity(THEME_TOKEN_DEFINITIONS.len());
        let default_fallback_color = hsla_from_rgb_u8(255, 255, 255, 1.0);

        for def in THEME_TOKEN_DEFINITIONS {
            let raw = tokens
                .get(def.id)
                .map(String::as_str)
                .unwrap_or_else(|| default_token_str(def, tone));
            let parsed = parse_token_value(def, raw, tone, default_fallback_color);
            by_id.insert(def.id, parsed);
            by_css_var.insert(def.css_variable, def.id);
        }

        Self {
            tone,
            by_id,
            by_css_var,
        }
    }

    /// Number of resolved token definitions (always `THEME_TOKEN_DEFINITIONS.len()` = 168).
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Returns `true` when zero tokens are stored.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Looks up a typed token value by canonical ID (`"color.primary.500"`) or CSS variable (`"--te-primary-500"`).
    pub fn get(&self, id_or_var: &str) -> Option<&ResolvedTokenValue> {
        if let Some(val) = self.by_id.get(id_or_var) {
            return Some(val);
        }
        self.by_css_var
            .get(id_or_var)
            .and_then(|id| self.by_id.get(id))
    }

    /// Returns a resolved `Hsla` color for `id_or_var` (or `None` if absent/non-color).
    pub fn color_opt(&self, id_or_var: &str) -> Option<Hsla> {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Color(c)) => Some(*c),
            _ => None,
        }
    }

    /// Returns a resolved `Hsla` color, falling back to neutral contrast-safe ink.
    pub fn color(&self, id_or_var: &str) -> Hsla {
        self.color_opt(id_or_var)
            .unwrap_or_else(|| match self.tone {
                ThemeTone::PureWhite => hsla_from_rgb_u8(15, 23, 42, 1.0),
                ThemeTone::Dark => hsla_from_rgb_u8(247, 247, 242, 1.0),
            })
    }

    /// Returns resolved pixel length for `id_or_var` (`clamp(..., vw, ...)` evaluated at `viewport_width_px`).
    pub fn length(&self, id_or_var: &str, viewport_width_px: f32) -> Pixels {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Length { raw, px: cached }) => {
                if raw.contains("vw") || raw.contains("clamp(") {
                    px(parse_css_length_px(raw, viewport_width_px).unwrap_or(*cached))
                } else {
                    px(*cached)
                }
            }
            Some(ResolvedTokenValue::Number { value, .. }) => px(*value),
            _ => px(0.0),
        }
    }

    /// Returns a resolved numeric scalar (`%` parsed as raw percent points e.g. `94.0`, or scalar e.g. `0.94`).
    pub fn number(&self, id_or_var: &str) -> f32 {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Number { value, .. }) => *value,
            Some(ResolvedTokenValue::Length { px, .. }) => *px,
            _ => 0.0,
        }
    }

    /// Returns a `[0.0, 1.0]` normalized ratio for percentage or `[0..1]` numeric tokens.
    pub fn unit_ratio(&self, id_or_var: &str) -> f32 {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Number {
                value,
                is_percent: true,
                ..
            }) => (*value / 100.0).clamp(0.0, 2.0),
            Some(ResolvedTokenValue::Number {
                value,
                is_percent: false,
                ..
            }) => *value,
            _ => 1.0,
        }
    }

    /// Returns parsed GPUI [`BoxShadow`] layers for `id_or_var`.
    pub fn shadows(&self, id_or_var: &str) -> Vec<BoxShadow> {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Shadow(layers)) => layers.clone(),
            _ => Vec::new(),
        }
    }

    /// Returns parsed multi-stop [`ResolvedGradient`] if present.
    pub fn gradient(&self, id_or_var: &str) -> Option<&ResolvedGradient> {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Gradient(g)) => Some(g),
            _ => None,
        }
    }

    /// Returns parsed filter chain (`blur / saturate / brightness`).
    pub fn filter(&self, id_or_var: &str) -> ResolvedFilter {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Filter(f)) => *f,
            _ => ResolvedFilter::default(),
        }
    }

    /// Returns parsed easing curve (`cubic-bezier`).
    pub fn easing(&self, id_or_var: &str) -> CubicBezier {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Easing(c)) => *c,
            _ => CubicBezier::default(),
        }
    }

    /// Returns ordered font stack entries.
    pub fn fonts(&self, id_or_var: &str) -> &[SharedString] {
        match self.get(id_or_var) {
            Some(ResolvedTokenValue::Font(list)) => list.as_slice(),
            _ => &[],
        }
    }
}

/// Consolidated semantic Bohr control & chrome palette derived from [`ResolvedThemeTokens`].
///
/// Mirrors the `--te-control-*`, `--te-switch-*`, `--te-player-progress-*`, and `--te-dialog-*`
/// derived CSS variables from `src/renderer/src/assets/base.css`.
#[derive(Debug, Clone)]
pub struct BohrPalette {
    pub tone: ThemeTone,
    pub is_dark: bool,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_soft: Hsla,
    pub primary_line: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub on_danger: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
    pub app_bg: Hsla,
    pub card_bg: Hsla,
    pub card_border: Hsla,
    pub subtle_bg: Hsla,
    pub hover_bg: Hsla,
    pub active_bg: Hsla,
    pub fg: Hsla,
    pub fg_muted: Hsla,
    pub neutral_100: Hsla,
    pub neutral_200: Hsla,
    pub neutral_300: Hsla,
    pub neutral_500: Hsla,
    pub neutral_700: Hsla,
    pub neutral_900: Hsla,
    pub glass_bg: Hsla,
    pub glass_bg_strong: Hsla,
    pub glass_border: Hsla,
    pub glass_shadow: Vec<BoxShadow>,
    pub dialog_backdrop: Hsla,
    pub dialog_radius: Pixels,
    pub toast_radius: Pixels,
    pub search_radius: Pixels,
    pub control_radius_sm: Pixels,
    pub control_radius_md: Pixels,
    pub control_radius_lg: Pixels,
    pub switch_track: Hsla,
    pub switch_track_active: Hsla,
    pub switch_thumb_bg: Hsla,
    pub switch_thumb_shadow: BoxShadow,
    pub player_progress_track: Hsla,
    pub player_progress_fill: Background,
    pub player_progress_height: Pixels,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hover: Hsla,
    pub font_family: SharedString,
    pub font_size_body: Pixels,
}

/// Resolved GPUI-ready appearance configuration for one [`AppearanceLayerScope`].
#[derive(Debug, Clone)]
pub struct ResolvedAppearanceLayer {
    pub scope: AppearanceLayerScope,
    pub layer_tone: AppearanceLayerTone,
    pub material_mode: ComponentMaterialMode,
    pub raw: AppearanceControlLayers,
    pub body_fill: Option<Hsla>,
    pub effect_shadow: Option<BoxShadow>,
    pub effect_motion: AppearanceEffectMotion,
    pub effect_placement: LayerPlacement,
    pub skin_enabled: bool,
    pub skin_image: SharedString,
    pub skin_opacity: f32,
    pub skin_scale: f32,
    pub skin_offset_x: f32,
    pub skin_offset_y: f32,
    pub skin_placement: LayerPlacement,
    pub skin_fit: SkinFitMode,
    pub skin_frame: SkinFrameInsets,
}

impl ResolvedAppearanceLayer {
    pub fn uses_liquid_glass(&self, inherited: bool) -> bool {
        self.material_mode == ComponentMaterialMode::LiquidGlass
            || (self.material_mode == ComponentMaterialMode::Theme && inherited)
    }

    /// Converts UV frame percentage insets (`0..45%`) into concrete pixels.
    pub fn skin_frame_pixels(&self, width_px: f32, height_px: f32) -> [f32; 4] {
        let clamp_pct = |v: f64| (v as f32).clamp(0.0, 45.0) / 100.0;
        [
            clamp_pct(self.skin_frame.top) * height_px.max(0.0),
            clamp_pct(self.skin_frame.right) * width_px.max(0.0),
            clamp_pct(self.skin_frame.bottom) * height_px.max(0.0),
            clamp_pct(self.skin_frame.left) * width_px.max(0.0),
        ]
    }
}

/// UI spacing/row density scale synced with `AppSettings::ui_density`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiDensityMode {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl UiDensityMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "comfortable" => Self::Comfortable,
            _ => Self::Standard,
        }
    }

    pub const fn scale(self) -> f32 {
        match self {
            Self::Compact => 0.88,
            Self::Standard => 1.0,
            Self::Comfortable => 1.12,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct LegacyArtwork {
    navigation: IndexMap<ThemeIconSlot, String>,
    settings: IndexMap<crate::workspaces::settings_workspace::SettingsSectionKey, std::sync::Arc<gpui::Image>>,
    home: Option<std::sync::Arc<gpui::Image>>,
}

/// Active Theme Workshop live trial / installed theme overlay injected into [`ActiveThemeState`].
#[derive(Debug, Clone, PartialEq)]
pub struct WorkshopRuntimeState {
    pub asset_data: std::sync::Arc<IndexMap<String,String>>,
    artwork: std::sync::Arc<[LegacyArtwork; 2]>,
    pub native_stylesheet: std::sync::Arc<twilight_theme::native_style::NativeStylesheet>,
    pub project_id: String,
    pub is_preview: bool,
    pub compiled: std::sync::Arc<WorkshopCompiledTheme>,
    pub pure_white_layers: IndexMap<WorkshopSurface, Vec<WorkshopLayer>>,
    pub dark_layers: IndexMap<WorkshopSurface, Vec<WorkshopLayer>>,
    pub font_overrides: IndexMap<String, String>,
}

impl WorkshopRuntimeState {
    // Resolve legacy CSS against the original semantic elements, without applying
    // the old page layout to Nova. Both tones share decoded image payloads.
    fn legacy_artwork(
        sheet: &twilight_theme::native_style::NativeStylesheet, tone: ThemeTone,
        images: &mut IndexMap<String, std::sync::Arc<gpui::Image>>,
    ) -> LegacyArtwork {
        use crate::workspaces::settings_workspace::SettingsSectionKey as Key;
        use twilight_theme::native_style::{BackgroundImage, ComputedStyleCache, Element, ElementTree, PseudoElement};
        let mut tree = ElementTree::default();
        let root = tree.push(Element::new("html", &[]).attribute("data-theme", tone.as_str()), None);
        let menu = tree.push(Element::new("nav", &["side-menu"]), Some(root));
        let mut nodes = Vec::new();
        for info in twilight_theme::modes::THEME_ICON_SLOT_REGISTRY {
            if !info.id.starts_with("navigation.") { continue; }
            let classes: &[&str] = if info.slot == ThemeIconSlot::NavigationNetwork {
                &["menu-item", "menu-item-network"]
            } else {
                &["menu-item"]
            };
            let row = tree.push(Element::new("button", classes), Some(menu));
            let icon = Element::new("span", &["item-icon"]).attribute("data-theme-icon-slot", info.id);
            nodes.push((info.slot, tree.push(icon, Some(row))));
        }
        let settings = tree.push(Element::new("nav", &["settings-preview-nav"]), Some(root));
        let mut sections = Vec::new();
        for (key, class) in [
            (Key::General, "pi-sliders-h"), (Key::Playback, "pi-volume-up"),
            (Key::Appearance, "pi-palette"), (Key::Lyrics, "pi-align-left"),
            (Key::Storage, "pi-database"), (Key::Hotkeys, "pi-key"),
            (Key::System, "pi-bolt"), (Key::Updates, "pi-info-circle"),
        ] {
            let row = tree.push(Element::new("button", &["preview-nav-item"]), Some(settings));
            // Older packages targeted the desktop-lyrics shortcut directly.
            let mut classes = vec!["pi", class];
            if key == Key::Lyrics {
                classes.push("pi-window-maximize");
            }
            let icon = tree.push(Element::new("i", &classes), Some(row));
            sections.push((key, tree.push(Element::pseudo(PseudoElement::After), Some(icon))));
        }
        let home = tree.push(Element::new("main", &["home"]), Some(root));
        let card = tree.push(Element::new("section", &["feature-card"]), Some(home));
        let backdrop = tree.push(Element::new("div", &["feature-backdrop"]), Some(card));
        let hero = tree.push(Element::pseudo(PseudoElement::Before), Some(backdrop));
        let mut cache = ComputedStyleCache::new();
        let defaults = IndexMap::new();
        let mut background = |node| {
            let style = sheet.compute_shared_with_cache(&tree, node, &defaults, None, &mut cache);
            let layer = style.patch.background_layers.as_ref()?.first()?;
            let BackgroundImage::Url(url) = &layer.image else { return None };
            (sheet.inline_image(url).is_some() || (url.starts_with("data:image/")
                && twilight_theme::assets::is_theme_image_source(url))).then(|| url.clone())
        };
        let navigation = nodes.into_iter().filter_map(|(slot, node)| Some((slot, background(node)?))).collect();
        let mut image = |node| {
            let url = background(node)?;
            if let Some(cached) = images.get(&url) {
                return Some(cached.clone());
            }
            let (format, bytes) = crate::icons::decode_data_uri_asset(sheet.inline_image(&url).unwrap_or(&url))?;
            let image = std::sync::Arc::new(gpui::Image::from_bytes(format, bytes));
            images.insert(url, image.clone());
            Some(image)
        };
        let settings = sections.into_iter().filter_map(|(key, node)| Some((key, image(node)?))).collect();
        LegacyArtwork { navigation, settings, home: image(hero) }
    }

    pub fn from_project(project:&twilight_theme::WorkshopProject,is_preview:bool)->Option<Self>{
        let compiled=twilight_theme::compile_workshop_theme(project).ok()?;
        let layers=project.layers.clone().unwrap_or_default();
        let native_stylesheet = twilight_theme::native_style::NativeStylesheet::parse_cached(&compiled.css).ok()?;
        let artwork = if ["data-theme-icon-slot", "menu-item-network", "settings-preview-nav", "feature-backdrop"]
            .iter().any(|selector| compiled.css.contains(selector)) {
            let mut images = IndexMap::new();
            [ThemeTone::PureWhite, ThemeTone::Dark].map(|tone| Self::legacy_artwork(&native_stylesheet, tone, &mut images))
        } else { Default::default() };
        Some(Self{project_id:project.id.clone(),is_preview,
            artwork: std::sync::Arc::new(artwork),
            native_stylesheet, compiled: std::sync::Arc::new(compiled),
            asset_data:std::sync::Arc::new(project.assets.iter().flatten().filter(|a|a.r#type==twilight_theme::ThemeAssetType::Image).map(|a|(a.id.clone(),a.data_url.clone())).collect()),
            pure_white_layers:layers.pure_white,dark_layers:layers.dark,font_overrides:project.fonts.clone().unwrap_or_default()})
    }
}

/// Runtime window transparency & blur configuration projected from `AppSettings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowTransparencyFx {
    pub enabled: bool,
    pub surface_opacity: f32,
    pub surface_blur: f32,
    pub card_opacity: f32,
    pub card_blur: f32,
}

impl Default for WindowTransparencyFx {
    fn default() -> Self {
        Self {
            enabled: false,
            surface_opacity: 55.0,
            surface_blur: 0.0,
            card_opacity: 60.0,
            card_blur: 24.0,
        }
    }
}

/// GPUI global storing the active theme selection, tone, overrides, appearance layers, and parsed 168 tokens.
#[derive(Debug, Clone)]
pub struct ActiveThemeState {
    pub(crate) media_revision: u64,
    pub native_assets: Option<std::sync::Arc<crate::theme_assets::NativeThemeAssets>>,
    pub selection: ThemeSelection,
    pub user_profile: Option<ThemeProfileV2>,
    pub mode: ThemeMode,
    pub system_is_dark: bool,
    pub timed_tone_override: Option<ThemeTone>,
    pub tone: ThemeTone,
    pub surface_material: SurfaceMaterial,
    pub liquid_glass: LiquidGlassSettings,
    pub appearance_layers: AppearanceLayersSettings,
    pub card_appearance: CardAppearanceSettings,
    pub app_background: AppBackgroundSettings,
    pub now_playing_background: String,
    pub now_playing_fluid_speed: f64,
    pub now_playing_audio_reactive: bool,
    pub window_transparency: WindowTransparencyFx,
    pub font_family: String,
    pub font_rendering: AppFontRendering,
    pub ui_density: UiDensityMode,
    pub theme_window_inheritance: ThemeWindowInheritance,
    pub workshop_runtime: Option<WorkshopRuntimeState>,
    // Nova keeps the installed document off the app shell. Only shared playback
    // surfaces opt into this resolved snapshot; it never contains another override.
    pub(crate) playback_override: Option<std::sync::Arc<Self>>,
    pub cover_accent_color: Option<String>,
    pub preference_accents: Option<[String; 2]>,
    /// The Nova print language. Applies only while the Nova layout draws the shell.
    pub nova_look: twilight_theme::NovaLook,
    /// Last edition the global was resolved for (`true` = Nova).
    pub(crate) nova_edition: bool,
    /// Whether `nova_look` is folded into the resolved tokens of this snapshot.
    pub(crate) nova_look_live: bool,
    /// The theme's own paper and ink for the resolved tone, before the Nova look recolours them.
    pub nova_base: [String; 2],
    pub runtime: ResolvedThemeRuntime,
    pub tokens: ResolvedThemeTokens,
    pub palette: BohrPalette,
}

impl Global for ActiveThemeState {}

fn next_theme_revision() -> u64 {
    static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Default for ActiveThemeState {
    fn default() -> Self {
        Self::new(
            ThemeSelection::default(),
            None,
            ThemeMode::Dark,
            true,
            LiquidGlassSettings::default(),
            default_appearance_layers(),
            None,
        )
    }
}

impl ActiveThemeState {
    /// Constructs a full theme state from explicit inputs and resolves all 168 tokens immediately.
    pub fn new(
        selection: ThemeSelection,
        user_profile: Option<ThemeProfileV2>,
        mode: ThemeMode,
        system_is_dark: bool,
        liquid_glass: LiquidGlassSettings,
        appearance_layers: AppearanceLayersSettings,
        cover_accent_color: Option<String>,
    ) -> Self {
        let tone = mode.resolve_tone(system_is_dark);
        let runtime = resolve_theme_runtime(
            &selection,
            user_profile.as_ref(),
            tone,
            cover_accent_color.as_deref(),
            &liquid_glass,
        );
        let tokens = ResolvedThemeTokens::from_runtime_tokens(tone, &runtime.tokens);
        let font_family = String::from("system");
        let palette = build_bohr_palette(&tokens, &font_family);
        let mut state = Self {
            media_revision: next_theme_revision(),
            native_assets: None,
            selection,
            user_profile,
            mode,
            system_is_dark,
            timed_tone_override: None,
            tone,
            surface_material: SurfaceMaterial::Standard,
            liquid_glass,
            appearance_layers,
            card_appearance: CardAppearanceSettings::default(),
            app_background: AppBackgroundSettings::default(),
            now_playing_background: String::from("blur"),
            now_playing_fluid_speed: 1.0,
            now_playing_audio_reactive: true,
            window_transparency: WindowTransparencyFx::default(),
            font_family,
            font_rendering: AppFontRendering::Auto,
            ui_density: UiDensityMode::Standard,
            theme_window_inheritance: ThemeWindowInheritance::default(),
            workshop_runtime: None,
            playback_override: None,
            cover_accent_color,
            preference_accents: None,
            nova_look: twilight_theme::NovaLook::default(),
            nova_edition: false,
            nova_look_live: false,
            nova_base: Default::default(),
            runtime,
            tokens,
            palette,
        };
        state.refresh_solid_liquid_environment("local", None);
        state
    }

    /// Constructs an [`ActiveThemeState`] directly from one of the 7 built-in presets.
    pub fn from_preset(
        preset_id: BuiltInThemePresetId,
        mode: ThemeMode,
        system_is_dark: bool,
    ) -> Self {
        Self::new(
            ThemeSelection::Builtin { id: preset_id },
            None,
            mode,
            system_is_dark,
            LiquidGlassSettings::default(),
            default_appearance_layers(),
            None,
        )
    }

    /// Registers a default [`ActiveThemeState`] as a GPUI global if not already installed.
    pub fn init_global(cx: &mut App) {
        if cx.try_global::<Self>().is_none() {
            cx.set_global(Self::default());
        }
    }

    /// Reads the active global [`ActiveThemeState`] (panicking only if `init_global` was never called).
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Reads the active global state if set, falling back to `None`.
    pub fn try_global(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
    }

    /// Saving edits forks the default preset into a user profile without changing its layout.
    pub fn supports_nova_layout(&self) -> bool {
        if self.workshop_runtime.is_some() {
            return false;
        }
        let default = BuiltInThemePresetId::TwilightEchoDefault;
        match &self.selection {
            ThemeSelection::Builtin { id } => *id == default,
            ThemeSelection::User { id } => self.user_profile.as_ref().is_some_and(|profile| {
                &profile.id == id
                    && match &profile.source {
                        Some(source) => source.preset_id == default,
                        None => profile.base_theme_id == default.as_str(),
                    }
            }),
            ThemeSelection::Plugin { .. } => self.playback_override.is_some(),
        }
    }

    /// Mutates the global [`ActiveThemeState`] in place and keeps derived tokens & palette synchronized.
    pub fn update_global(cx: &mut App, update: impl FnOnce(&mut Self)) {
        if cx.try_global::<Self>().is_none() {
            cx.set_global(Self::default());
        }
        cx.update_global::<Self, _>(|state, cx| {
            update(state);
            state.recompute_for_edition(crate::classic_frontend(cx));
            state.publish_nova_look();
        });
    }

    /// Hands the live look to Nova's pure drawing helpers ([`crate::nova`]).
    /// Only the app-wide global publishes; previews and window clones never do.
    pub fn publish_nova_look(&self) {
        crate::nova::publish(self.nova_look_live.then_some(&self.nova_look));
    }

    /// Whether the Nova look is folded into this snapshot's tokens.
    pub fn nova_look_live(&self) -> bool {
        self.nova_look_live
    }

    /// Replaces the Nova print language.
    pub fn set_nova_look(&mut self, look: twilight_theme::NovaLook) {
        self.nova_look = look;
        self.recompute();
    }

    /// Switches to one of the 7 built-in presets and clears `user_profile`.
    pub fn set_preset(&mut self, preset_id: BuiltInThemePresetId) {
        self.clear_workshop();
        self.selection = ThemeSelection::Builtin { id: preset_id };
        self.user_profile = None;
        self.recompute();
    }

    /// Switches to an arbitrary preset/user/plugin profile selection.
    pub fn set_profile(&mut self, selection: ThemeSelection, user_profile: Option<ThemeProfileV2>) {
        if self.selection != selection {
            self.clear_workshop();
        }
        self.selection = selection;
        if let Some(ref profile) = user_profile {
            if let Some(ref layers) = profile.appearance_layers {
                self.appearance_layers = layers.clone();
            }
        }
        self.user_profile = user_profile;
        self.recompute();
    }

    /// Updates light/dark/system mode and OS polarity.
    pub fn set_mode(&mut self, mode: ThemeMode, system_is_dark: bool) {
        self.mode = mode;
        self.system_is_dark = system_is_dark;
        self.recompute();
    }

    /// Updates Liquid Glass settings and recomputes optical runtime state.
    pub fn set_liquid_glass(&mut self, settings: LiquidGlassSettings) {
        self.liquid_glass = settings;
        self.recompute();
    }

    /// Updates the `7 scopes x 2 tones` appearance layers configuration.
    pub fn set_appearance_layers(&mut self, layers: AppearanceLayersSettings) {
        self.appearance_layers = layers;
        self.media_revision = next_theme_revision();
    }

    /// Updates surface material mode (`standard | liquidGlass`).
    pub fn set_surface_material(&mut self, material: SurfaceMaterial) {
        self.surface_material = material;
        self.recompute();
    }

    /// Updates global and per-tone card appearance overrides.
    pub fn set_card_appearance(&mut self, card: CardAppearanceSettings) {
        self.card_appearance = card;
        self.recompute();
    }

    /// Updates global and per-page custom background settings.
    pub fn set_app_background(&mut self, background: AppBackgroundSettings) {
        self.app_background = background;
        self.recompute();
    }

    /// Updates global app font family & font rendering preference.
    pub fn set_font_settings(
        &mut self,
        font_family: impl Into<String>,
        rendering: AppFontRendering,
    ) {
        self.font_family = normalize_app_font_family(Some(&font_family.into()));
        self.font_rendering = rendering;
        self.recompute();
    }

    /// Updates UI density scale (`compact | standard | comfortable`).
    pub fn set_ui_density(&mut self, density: UiDensityMode) {
        self.ui_density = density;
        self.media_revision = next_theme_revision();
    }

    /// Updates companion-window theme inheritance (`mini_player`, `desktop_lyrics`).
    pub fn set_theme_window_inheritance(&mut self, inheritance: ThemeWindowInheritance) {
        self.theme_window_inheritance = inheritance;
        self.media_revision = next_theme_revision();
    }

    /// Updates active Theme Workshop live preview or installed runtime state.
    pub fn set_workshop_runtime(&mut self, runtime: Option<WorkshopRuntimeState>) {
        self.playback_override = None;
        self.workshop_runtime = runtime;
        self.recompute();
    }

    pub fn clear_workshop(&mut self) {
        self.workshop_runtime = None;
        self.playback_override = None;
    }

    pub fn playback_theme(&self) -> &Self {
        self.playback_override.as_deref().unwrap_or(self)
    }

    /// Updates preference light/dark accent colors (`[pure_white, dark]`).
    pub fn set_preference_accents(&mut self, accents: Option<[String; 2]>) {
        self.preference_accents = accents;
        self.recompute();
    }

    /// Resolves the effective card appearance theme for the active tone when enabled.
    pub fn resolved_card_theme(&self) -> Option<&CardAppearanceTheme> {
        if !self.card_appearance.enabled {
            return None;
        }
        Some(match self.tone {
            ThemeTone::PureWhite => &self.card_appearance.light,
            ThemeTone::Dark => &self.card_appearance.dark,
        })
    }

    /// Use the listener's setting unless the current theme specifies a player backdrop.
    pub fn player_backdrop(&self) -> ThemePlayerBackdrop {
        let mode = self.playback_theme().runtime.modes.player.as_ref().and_then(|p| p.backdrop);
        match mode.unwrap_or_default() {
            ThemePlayerBackdrop::Follow => match self.now_playing_background.as_str() {
                "fluid" => ThemePlayerBackdrop::Fluid,
                "solid" => ThemePlayerBackdrop::Solid,
                _ => ThemePlayerBackdrop::CoverBlur,
            },
            backdrop => backdrop,
        }
    }

    /// Resolves background appearance (`kind`, `color`, `image`, `effect`, `palette`) for `page`.
    pub fn resolved_page_background(
        &self,
        page: Option<AppBackgroundPage>,
    ) -> ResolvedBackgroundAppearance {
        let layer_tone = match self.tone {
            ThemeTone::PureWhite => AppearanceLayerTone::Light,
            ThemeTone::Dark => AppearanceLayerTone::Dark,
        };
        let mut resolved = resolve_background_appearance(&self.app_background, page, layer_tone);
        // A global tint (including the onboarding swatches) is not a replacement
        // for the album artwork. Keep dedicated player overrides and wallpapers.
        if page == Some(AppBackgroundPage::Player)
            && matches!(self.player_backdrop(), ThemePlayerBackdrop::Fluid | ThemePlayerBackdrop::CoverBlur)
            && resolved.color_override
            && !resolved.has_image
            && self.app_background.pages.get(&AppBackgroundPage::Player).is_none_or(|p| p.inherit)
        {
            resolved.custom_background = false;
            resolved.color_override = false;
            resolved.image_override = false;
            resolved.effect = Default::default();
        }
        resolved
    }

    /// Returns active Theme Workshop shell layout override if set.
    pub fn effective_shell_layout(&self) -> Option<&ThemeShellLayout> {
        self.workshop_runtime
            .as_ref()
            .and_then(|ws| ws.compiled.structured.layout())
    }

    /// Resolves active font stack string honoring `font_family` override if non-system.
    pub fn resolved_font_stack(&self) -> Option<String> {
        resolve_app_font_stack(Some(&self.font_family))
    }

    /// Returns active workshop decoration layers for `surface` and current tone.
    pub fn workshop_layers_for(&self, surface: WorkshopSurface) -> &[WorkshopLayer] {
        let Some(ws) = &self.workshop_runtime else {
            return &[];
        };
        let map = match self.tone {
            ThemeTone::PureWhite => &ws.pure_white_layers,
            ThemeTone::Dark => &ws.dark_layers,
        };
        map.get(&surface).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Updates track/album dominant cover color (`#rrggbb`) and re-solves adaptive accent tokens.
    pub fn update_cover_accent(&mut self, cover_accent: Option<&str>) {
        self.cover_accent_color = cover_accent.map(str::to_string);
        self.recompute();
    }

    /// Recomputes `tone`, `runtime`, `tokens` (all 168), and `palette` from current fields.
    pub fn recompute(&mut self) {
        self.recompute_scoped(self.playback_override.is_none());
    }

    /// Reuse the installed snapshot when changing editions, never a newer draft.
    /// Live trials belong to the editor window and keep their full document.
    pub fn recompute_for_edition(&mut self, classic: bool) {
        self.nova_edition = !classic;
        self.recompute_scoped(classic);
    }

    fn recompute_scoped(&mut self, classic: bool) {
        if let Some(previous) = self.playback_override.take()
            && previous.selection == self.selection && self.workshop_runtime.is_none()
        {
            self.workshop_runtime = std::sync::Arc::unwrap_or_clone(previous).workshop_runtime;
        }
        let scoped = !classic && self.workshop_runtime.as_ref().is_some_and(|ws| !ws.is_preview);
        let installed = if scoped { self.workshop_runtime.take() } else { None };
        self.nova_look_live = self.nova_edition && (installed.is_some() || self.supports_nova_layout());
        self.resolve_current();
        if let Some(workshop) = installed {
            let mut playback = self.clone();
            playback.nova_look_live = false;
            playback.workshop_runtime = Some(workshop);
            playback.resolve_current();
            self.playback_override = Some(std::sync::Arc::new(playback));
        }
    }

    fn resolve_current(&mut self) {
        self.media_revision = next_theme_revision();
        self.tone = self
            .timed_tone_override
            .unwrap_or_else(|| self.mode.resolve_tone(self.system_is_dark));
        self.runtime = resolve_theme_runtime(
            &self.selection,
            self.user_profile.as_ref(),
            self.tone,
            self.cover_accent_color.as_deref(),
            &self.liquid_glass,
        );
        if let Some(colors) = &self.preference_accents {
            let accent = twilight_theme::resolve_app_accent_color(
                &colors[usize::from(self.tone == ThemeTone::Dark)],
            );
            let bg = self
                .runtime
                .tokens
                .get("surface.app")
                .map(String::as_str)
                .unwrap_or(self.tone.default_canvas());
            let overrides =
                twilight_theme::create_theme_accent_token_overrides(&accent, self.tone, bg, false);
            // Preserve explicit user Studio/Adjust overrides (both on User profiles and edited Built-in clones).
            let authored_profile = self.user_profile.as_ref();
            let builtin_base =
                authored_profile.and_then(|p| twilight_theme::get_built_in_theme_preset(&p.id));
            let from_cover = authored_profile.is_some_and(|p| {
                p.modes.appearance.as_ref().and_then(|m| m.accent_source)
                    == Some(twilight_theme::ThemeAppearanceAccentSource::Cover)
            });
            let has_explicit_primary = authored_profile.is_some_and(|p| {
                let user_val = p.overrides.for_tone(self.tone).get("color.primary.500");
                match builtin_base {
                    None => user_val.is_some(),
                    Some(base) => {
                        user_val.is_some()
                            && user_val
                                != base.overrides.for_tone(self.tone).get("color.primary.500")
                    }
                }
            });
            for (k, v) in overrides {
                let has_explicit_override = authored_profile.is_some_and(|p| {
                    let user_val = p.overrides.for_tone(self.tone).get(&k);
                    match builtin_base {
                        None => user_val.is_some(),
                        Some(base) => {
                            user_val.is_some()
                                && user_val != base.overrides.for_tone(self.tone).get(&k)
                        }
                    }
                });
                if !from_cover && !has_explicit_primary && !has_explicit_override {
                    self.runtime.tokens.insert(k, v);
                }
            }
            self.runtime.css_variables =
                twilight_theme::theme_tokens_to_css_variables(&self.runtime.tokens);
        }
        if let Some(ws) = &self.workshop_runtime {
            if let Some(ws_modes) = ws.compiled.structured.modes() {
                self.runtime.modes = resolve_theme_modes(Some(ws_modes), Some(&self.runtime.modes));
            }
            let computed=ws.native_stylesheet.root_style(self.tone,&self.runtime.css_variables,&self.runtime.data_attributes);
            self.runtime.tokens.extend(computed.theme_tokens());
            self.runtime.css_variables = std::sync::Arc::unwrap_or_clone(computed.variables);
        }
        if self.card_appearance.enabled {
            let card_theme = match self.tone {
                ThemeTone::PureWhite => &self.card_appearance.light,
                ThemeTone::Dark => &self.card_appearance.dark,
            };
            for (k, v) in card_css_variables(card_theme) {
                self.runtime.css_variables.insert(k, v);
            }
            if let Some(bg) = self.runtime.css_variables.get("--te-card-bg").cloned() {
                self.runtime.tokens.insert("surface.card".into(), bg);
            }
            if let Some(border) = self.runtime.css_variables.get("--te-card-border").cloned() {
                self.runtime
                    .tokens
                    .insert("surface.cardBorder".into(), border);
            }
            if let Some(radius) = self.runtime.css_variables.get("--te-card-radius").cloned() {
                self.runtime
                    .tokens
                    .insert("shape.cardRadius".into(), radius);
            }
        }
        for (k, v) in app_font_css_variables(Some(&self.font_family)) {
            self.runtime.css_variables.insert(k, v);
        }
        if let Some(stack) = resolve_app_font_stack(Some(&self.font_family)) {
            self.runtime
                .tokens
                .insert("typography.sans".into(), stack.clone());
            self.runtime
                .tokens
                .insert("typography.display".into(), stack.clone());
            self.runtime
                .tokens
                .insert("typography.rounded".into(), stack);
        }
        for (k, v) in app_font_rendering_css_variables(self.font_rendering) {
            self.runtime.css_variables.insert(k, v);
        }
        if self.nova_look_live {
            self.apply_nova_look_tokens();
        }
        self.tokens = ResolvedThemeTokens::from_runtime_tokens(self.tone, &self.runtime.tokens);
        self.palette = build_bohr_palette(&self.tokens, &self.font_family);
        if self.window_transparency.enabled {
            let surf_alpha = (self.window_transparency.surface_opacity / 100.0).clamp(0.2, 1.0);
            let card_alpha = (self.window_transparency.card_opacity / 100.0).clamp(0.0, 1.0);
            self.palette.app_bg.a *= surf_alpha;
            if !self.card_appearance.enabled {
                self.palette.card_bg.a *= card_alpha;
                self.palette.subtle_bg.a *= card_alpha;
            }
        }
        self.refresh_solid_liquid_environment("local", None);
    }

    /// Paper, ink and a fixed accent are plain tokens, so every Nova surface,
    /// including the ones drawn from the shared palette, follows them.
    fn apply_nova_look_tokens(&mut self) {
        let dark = self.tone == ThemeTone::Dark;
        self.nova_base = [
            self.runtime.tokens.get("surface.app").cloned().unwrap_or_else(|| self.tone.default_canvas().to_string()),
            self.runtime.tokens.get("shell.control.text").cloned().unwrap_or_default(),
        ];
        let look = &self.nova_look;
        let mut changed = false;
        if let Some(paper) = look.paper.pick(dark) {
            self.runtime.tokens.insert("surface.app".into(), paper.to_string());
            changed = true;
        }
        let paper = self
            .runtime
            .tokens
            .get("surface.app")
            .cloned()
            .unwrap_or_else(|| self.tone.default_canvas().to_string());
        if let Some(ink) = look.ink.pick(dark) {
            for id in ["shell.control.text", "settings.text.primary"] {
                self.runtime.tokens.insert(id.into(), ink.to_string());
            }
            if let (Some(i), Some(p)) =
                (twilight_theme::parse_theme_rgb(ink), twilight_theme::parse_theme_rgb(&paper))
            {
                let muted = twilight_theme::mix_theme_colors(i, p, 0.42);
                self.runtime
                    .tokens
                    .insert("settings.text.muted".into(), twilight_theme::theme_rgb_to_hex(muted));
            }
            changed = true;
        }
        if look.accent_source == twilight_theme::NovaAccentSource::Fixed
            && let Some(accent) = look.accent.pick(dark)
        {
            let overrides =
                twilight_theme::create_theme_accent_token_overrides(accent, self.tone, &paper, false);
            for (k, v) in overrides {
                self.runtime.tokens.insert(k, v);
            }
            changed = true;
        }
        if changed {
            self.runtime.css_variables =
                twilight_theme::theme_tokens_to_css_variables(&self.runtime.tokens);
            for (k, v) in app_font_css_variables(Some(&self.font_family)) {
                self.runtime.css_variables.insert(k, v);
            }
            for (k, v) in app_font_rendering_css_variables(self.font_rendering) {
                self.runtime.css_variables.insert(k, v);
            }
        }
    }

    /// Derived runtime values follow the visible page's substrate, independently
    /// from cover art and from the manual light/dark preference.
    pub(crate) fn apply_liquid_environment(&mut self,environment:&crate::liquid_environment::Environment,source:&str) {
        let glass=self.liquid_glass;
        let material=self.surface_material;
        let active = material != SurfaceMaterial::Transparent
            && (material == SurfaceMaterial::LiquidGlass || glass.navigation_enabled
                || glass.full_navigation_enabled || glass.titlebar_enabled
                || glass.playbar_enabled || glass.settings_navigation_enabled);
        if !active {
            self.runtime.css_variables.retain(|key,_|!key.starts_with("--te-lg-context-"));
            for key in ["data-te-liquid-glass-context","data-te-liquid-glass-source","data-te-liquid-glass-adaptive-tone","data-te-home-liquid-glass-adaptive-tone"] {self.runtime.data_attributes.shift_remove(key);}
            return;
        }
        self.runtime.css_variables.extend(environment.variables.clone());
        self.runtime.data_attributes.insert("data-te-liquid-glass-context".into(),environment.context.into());
        self.runtime.data_attributes.insert("data-te-liquid-glass-source".into(),source.into());
        let adaptive=if crate::liquid_environment::adaptive_dark(environment.luminance,self.tone==ThemeTone::Dark){"dark"}else{"light"};
        self.runtime.data_attributes.insert("data-te-liquid-glass-adaptive-tone".into(),adaptive.into());
        self.runtime.data_attributes.insert("data-te-home-liquid-glass-adaptive-tone".into(),adaptive.into());
        let tone=twilight_theme::resolve_liquid_glass_tone(if self.tone==ThemeTone::Dark{AppearanceLayerTone::Dark}else{AppearanceLayerTone::Light},glass.over_light,glass.adaptive_tone,Some(adaptive));
        self.runtime.liquid_glass_tone=tone;
        self.runtime.css_variables.extend(twilight_theme::liquid_glass_css_variables(if tone==AppearanceLayerTone::Dark{&glass.dark}else{&glass.light}));
    }
    pub(crate) fn refresh_solid_liquid_environment(&mut self,page:&str,color:Option<&str>) {
        let page_id=match page{"streaming"=>AppBackgroundPage::Streaming,"settings"=>AppBackgroundPage::Settings,"player"=>AppBackgroundPage::Player,_=>AppBackgroundPage::Local};
        let background=self.resolved_page_background(Some(page_id));
        let color=color.map(str::to_owned).or_else(||background.color_override.then(||if self.tone==ThemeTone::Dark{background.background.dark}else{background.background.light}))
            .or_else(||self.runtime.css_variables.get(&format!("--te-{page}-bg")).cloned())
            .or_else(||self.runtime.css_variables.get("--te-app-bg").cloned());
        let environment=color.as_deref().map(|c|crate::liquid_environment::solid(c,self.tone==ThemeTone::Dark))
            .unwrap_or_else(||crate::liquid_environment::fallback(self.tone==ThemeTone::Dark));
        self.apply_liquid_environment(&environment,if color.is_some(){"solid"}else{"fallback"});
    }

    /// Overlay only root values whose cascade changes for this viewport. Console
    /// themes also carry a custom tone/palette; resolving the original profile
    /// again here would erase those host-window choices.
    pub(crate) fn apply_media_environment(&mut self, environment: twilight_theme::native_style::MediaEnvironment) {
        if let Some(playback) = self.playback_override.as_mut() {
            std::sync::Arc::make_mut(playback).apply_media_environment(environment);
        }
        let Some(workshop) = &self.workshop_runtime else { return; };
        let before = workshop.native_stylesheet.root_style(self.tone, &self.runtime.css_variables, &self.runtime.data_attributes);
        let after = workshop.native_stylesheet.root_style_with_environment(self.tone, &self.runtime.css_variables, &self.runtime.data_attributes, Some(environment));
        let before_tokens = before.theme_tokens();
        let changed_tokens: IndexMap<_,_> = after.theme_tokens().into_iter()
            .filter(|(key,value)| before_tokens.get(key) != Some(value)).collect();
        for (key, value) in after.variables.iter() {
            if before.variables.get(key) != Some(value) {
                self.runtime.css_variables.insert(key.clone(), value.clone());
            }
        }
        if changed_tokens.is_empty() { return; }
        let old_palette = build_bohr_palette(&self.tokens, &self.font_family);
        self.runtime.tokens.extend(changed_tokens);
        self.tokens = ResolvedThemeTokens::from_runtime_tokens(self.tone, &self.runtime.tokens);
        let new_palette = build_bohr_palette(&self.tokens, &self.font_family);
        macro_rules! update_changed {
            ($($field:ident),+ $(,)?) => { $(if old_palette.$field != new_palette.$field { self.palette.$field = new_palette.$field; })+ };
        }
        update_changed!(primary, primary_hover, primary_soft, primary_line, on_accent,
            danger, danger_soft, on_danger, success, warning, info, app_bg, card_bg,
            card_border, subtle_bg, hover_bg, active_bg, fg, fg_muted, neutral_100,
            neutral_200, neutral_300, neutral_500, neutral_700, neutral_900, glass_bg,
            glass_bg_strong, glass_border, glass_shadow, dialog_backdrop, dialog_radius,
            toast_radius, search_radius, control_radius_sm, control_radius_md,
            control_radius_lg, switch_track, switch_track_active, switch_thumb_bg,
            switch_thumb_shadow, player_progress_track, player_progress_fill,
            player_progress_height, scrollbar_thumb, scrollbar_thumb_hover, font_family,
            font_size_body);
        if self.window_transparency.enabled {
            if old_palette.app_bg != new_palette.app_bg {
                self.palette.app_bg.a *= (self.window_transparency.surface_opacity/100.).clamp(0.2,1.);
            }
            if !self.card_appearance.enabled {
                let alpha = (self.window_transparency.card_opacity/100.).clamp(0.,1.);
                if old_palette.card_bg != new_palette.card_bg { self.palette.card_bg.a *= alpha; }
                if old_palette.subtle_bg != new_palette.subtle_bg { self.palette.subtle_bg.a *= alpha; }
            }
        }
    }

    /// Returns the active [`ThemeIconFamily`] (`outline | rounded | filled`).
    pub fn icon_family(&self) -> ThemeIconFamily {
        self.runtime
            .modes
            .icons
            .as_ref()
            .and_then(|i| i.family)
            .unwrap_or_default()
    }

    fn legacy_artwork(&self) -> Option<&LegacyArtwork> {
        let runtime = self.playback_theme().workshop_runtime.as_ref()?;
        Some(&runtime.artwork[usize::from(self.tone == ThemeTone::Dark)])
    }

    pub fn home_feature_image(&self) -> Option<std::sync::Arc<gpui::Image>> {
        self.legacy_artwork()?.home.clone()
    }

    pub(crate) fn settings_navigation_image(
        &self, key: crate::workspaces::settings_workspace::SettingsSectionKey,
    ) -> Option<std::sync::Arc<gpui::Image>> {
        self.legacy_artwork()?.settings.get(&key).cloned()
    }

    /// Resolves any custom icon URL (`theme-asset://` or `data:`) bound to `slot` in the active profile.
    pub fn custom_icon_url(&self, slot: ThemeIconSlot, _asset_base_url: &str) -> Option<String> {
        let workshop = if slot.as_str().starts_with("navigation.") {
            self.playback_theme().workshop_runtime.as_ref()
        } else {
            self.workshop_runtime.as_ref()
        };
        if let Some(twilight_theme::StructuredPluginTheme::V3 {
            icon_assets: Some(assets),
            ..
        }) = workshop.map(|runtime| &runtime.compiled.structured)
            && let Some(source) = assets.get(&slot)
        {
            return self.native_asset_url(source);
        }
        if let Some(url) = self.legacy_artwork().and_then(|art| art.navigation.get(&slot))
        {
            return self.native_asset_url(url);
        }
        let profile = self.user_profile.as_ref()?;
        let url = resolve_theme_icon_url(Some(profile), slot);
        if url.trim().is_empty() {
            None
        } else {
            self.native_asset_url(&url)
        }
    }

    pub fn native_asset_url(&self, source: &str) -> Option<String> {
        if source.starts_with("te-inline:") {
            return self.playback_theme().workshop_runtime.as_ref()?
                .native_stylesheet.inline_image(source).map(str::to_owned);
        }
        self.native_assets
            .as_ref()
            .map_or_else(|| Some(source.to_string()), |assets| assets.resolve(source))
    }

    /// Returns the active [`MaterialTone`] (`Light` or `Dark`) matching current polarity.
    pub fn material_tone(&self) -> MaterialTone {
        match self.tone {
            ThemeTone::PureWhite => MaterialTone::Light,
            ThemeTone::Dark => MaterialTone::Dark,
        }
    }

    /// Resolves `7 scopes x 2 tones` [`ResolvedAppearanceLayer`] for `scope` at current polarity.
    pub fn layer_for(&self, scope: AppearanceLayerScope) -> ResolvedAppearanceLayer {
        let layer_tone = match self.tone {
            ThemeTone::PureWhite => AppearanceLayerTone::Light,
            ThemeTone::Dark => AppearanceLayerTone::Dark,
        };
        let project_layers = self.workshop_runtime.as_ref()
            .filter(|ws| !ws.is_preview && scope != AppearanceLayerScope::PlayerBar)
            .and_then(|ws| match &ws.compiled.structured {
                twilight_theme::StructuredPluginTheme::V3 { appearance_layers, appearance, .. } => {
                    appearance_layers.as_ref().or_else(|| appearance.as_ref()?.appearance_layers.as_ref())
                }
                _ => None,
            });
        let raw = project_layers.and_then(|layers| layers.scopes.get(&scope))
            .or_else(|| self.appearance_layers.scopes.get(&scope))
            .map(|pair| match layer_tone {
                AppearanceLayerTone::Light => pair.light.clone(),
                AppearanceLayerTone::Dark => pair.dark.clone(),
            })
            .unwrap_or_else(|| AppearanceControlLayers::default_for(layer_tone));

        let material_mode = raw.material.mode;
        let body_fill = if raw.body.enabled {
            let mut color =
                parse_css_color(&raw.body.color).unwrap_or_else(|| self.palette.card_bg);
            color.a *= (raw.body.opacity as f32 / 100.0).clamp(0.0, 1.0);
            Some(color)
        } else {
            None
        };

        let effect_shadow = if raw.effect.enabled {
            let mut color =
                parse_css_color(&raw.effect.color).unwrap_or_else(|| self.palette.primary);
            color.a *= (raw.effect.opacity as f32 / 100.0).clamp(0.0, 1.0);
            Some(BoxShadow {
                color,
                offset: point(px(0.0), px(0.0)),
                blur_radius: px((raw.effect.blur as f32).max(0.0)),
                spread_radius: px((raw.effect.spread as f32).max(0.0)),
                inset: raw.effect.placement == LayerPlacement::Inside,
            })
        } else {
            None
        };

        ResolvedAppearanceLayer {
            scope,
            layer_tone,
            material_mode,
            effect_motion: raw.effect.motion,
            effect_placement: raw.effect.placement,
            skin_enabled: raw.skin.enabled && !raw.skin.image.trim().is_empty(),
            skin_image: SharedString::from(
                self.native_asset_url(&raw.skin.image).unwrap_or_default(),
            ),
            skin_opacity: (raw.skin.opacity as f32 / 100.0).clamp(0.0, 1.0),
            skin_scale: (raw.skin.scale as f32 / 100.0).clamp(0.1, 4.0),
            skin_offset_x: raw.skin.x as f32,
            skin_offset_y: raw.skin.y as f32,
            skin_placement: raw.skin.placement,
            skin_fit: raw.skin.fit,
            skin_frame: raw.skin.frame,
            raw,
            body_fill,
            effect_shadow,
        }
    }

    /// Interactive surfaces share the player's optics, not the navigation overrides.
    pub fn floating_controls_glass(&self) -> bool {
        self.surface_material == SurfaceMaterial::LiquidGlass
            || (self.surface_material != SurfaceMaterial::Transparent && self.liquid_glass.playbar_enabled)
    }

    /// Window chrome has a fixed foreground. Keep its lens in the same tone even
    /// when an unrelated surface samples a darker part of the backdrop.
    pub fn chrome_glass_params(
        theme: Option<&Self>,
        tone: MaterialTone,
        floating: bool,
        material: Option<&twilight_theme::ComponentMaterialSettings>,
    ) -> LiquidGlassSurfaceParams {
        let mut params = theme
            .map(|t| t.liquid_glass_surface_params(Default::default(), None))
            .unwrap_or_default();
        params.app_tone = tone;
        if floating {
            params.variant = twilight_gpu_fx::LiquidGlassVariant::Floating;
            params.settings.adaptive_tone = false;
        }
        if let Some(wt) = theme.map(|t| t.window_transparency).filter(|wt| wt.enabled) {
            let extra_blur = wt.card_blur.max(wt.surface_blur);
            let card_scale = (wt.card_opacity / 100.0).clamp(0.1, 1.0);
            for t in [&mut params.settings.light, &mut params.settings.dark] {
                t.blur_amount = t.blur_amount.max(extra_blur).clamp(0.0, 40.0);
                t.tint_opacity = (t.tint_opacity * card_scale).clamp(0.0, 100.0);
            }
        }
        if let Some(m) = material.filter(|m| m.mode == ComponentMaterialMode::LiquidGlass) {
            let custom = m.color_source == twilight_theme::ComponentMaterialColorSource::Custom;
            for t in [&mut params.settings.light, &mut params.settings.dark] {
                t.blur_amount = m.blur as f32;
                t.saturation = m.saturation as f32;
                // The lens already limits contrast. Only explicit pigment needs full opacity.
                t.tint_opacity = m.opacity as f32 * if floating && !custom { 0.16 } else { 1.0 };
                t.displacement_scale = (m.refraction as f32 / 8.0 * 100.0).clamp(0.0, 100.0);
            }
            if custom && let Some(c) = parse_css_color(&m.color) {
                let c: Rgba = c.into();
                params.tint_override = Some([c.r, c.g, c.b]);
            }
        }
        params
    }

    /// Builds GPU shader [`LiquidGlassSurfaceParams`] from the active theme & `LiquidGlassSettings`.
    pub fn liquid_glass_surface_params(
        &self,
        pointer: LiquidGlassPointerState,
        sampled_luminance: Option<f64>,
    ) -> LiquidGlassSurfaceParams {
        let to_fx_theme =
            |src: &twilight_theme::LiquidGlassTheme| twilight_gpu_fx::LiquidGlassTheme {
                displacement_scale: src.displacement_scale as f32,
                blur_amount: src.blur_amount as f32,
                saturation: src.saturation as f32,
                aberration_intensity: src.aberration_intensity as f32,
                elasticity: src.elasticity as f32,
                specular_opacity: src.specular_opacity as f32,
                tint_opacity: src.tint_opacity as f32,
            };
        let coverage = match self.liquid_glass.coverage {
            LiquidGlassCoverage::Functional => twilight_gpu_fx::LiquidGlassCoverage::Functional,
            LiquidGlassCoverage::Expanded => twilight_gpu_fx::LiquidGlassCoverage::Expanded,
        };
        let settings = twilight_gpu_fx::LiquidGlassSettings {
            coverage,
            follow_pointer: self.liquid_glass.follow_pointer,
            over_light: self.liquid_glass.over_light,
            adaptive_tone: self.liquid_glass.adaptive_tone,
            light: to_fx_theme(&self.liquid_glass.light),
            dark: to_fx_theme(&self.liquid_glass.dark),
            navigation_enabled: self.liquid_glass.navigation_enabled,
            playbar_enabled: self.liquid_glass.playbar_enabled,
            settings_navigation_enabled: self.liquid_glass.settings_navigation_enabled,
        };

        LiquidGlassSurfaceParams {
            settings,
            app_tone: self.material_tone(),
            sampled_luminance: sampled_luminance.or_else(||self.runtime.css_variables.get("--te-lg-context-luminance").and_then(|v|v.parse().ok())),
            pointer,
            tint_override: None,
            variant: if self.liquid_glass.coverage == LiquidGlassCoverage::Expanded {
                twilight_gpu_fx::LiquidGlassVariant::Clear
            } else {
                twilight_gpu_fx::LiquidGlassVariant::Regular
            },
            quality: twilight_gpu_fx::LiquidGlassQuality::Performance,
        }
    }
}

fn build_bohr_palette(tokens: &ResolvedThemeTokens, font_family_pref: &str) -> BohrPalette {
    let is_dark = tokens.tone == ThemeTone::Dark;
    let vp = DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX;
    let primary = tokens.color("color.primary.500");
    let primary_hover = tokens.color("color.primary.400");
    let on_accent = contrast_on_accent(primary);
    let danger = hsla_from_rgb_u8(220, 38, 38, 1.0);
    let neutral_300 = tokens.color("color.neutral.300");

    let scrollbar_thumb = if is_dark {
        hsla_from_rgb_u8(212, 212, 216, 0.28)
    } else {
        hsla_from_rgb_u8(71, 85, 105, 0.28)
    };
    let scrollbar_thumb_hover = if is_dark {
        hsla_from_rgb_u8(244, 244, 245, 0.5)
    } else {
        hsla_from_rgb_u8(51, 65, 85, 0.48)
    };

    let progress_fill = tokens
        .gradient("playback.progress.fill")
        .map(ResolvedGradient::to_gpui_background)
        .unwrap_or_else(|| primary.into());

    let font_family = resolve_app_font_stack(Some(font_family_pref))
        .and_then(|stack| parse_css_font_stack(&stack).into_iter().next())
        .or_else(|| tokens.fonts("typography.sans").first().cloned())
        .unwrap_or_else(|| SharedString::from("Inter"));

    BohrPalette {
        tone: tokens.tone,
        is_dark,
        primary,
        primary_hover,
        primary_soft: primary.opacity(0.10),
        primary_line: primary.opacity(0.22),
        on_accent,
        danger,
        danger_soft: danger.opacity(0.10),
        on_danger: Hsla::white(),
        success: tokens.color("color.success"),
        warning: tokens.color("color.warning"),
        info: tokens.color("color.info"),
        app_bg: tokens.color("surface.app"),
        card_bg: tokens.color("surface.card"),
        card_border: tokens.color("surface.cardBorder"),
        subtle_bg: tokens.color("surface.subtle"),
        hover_bg: tokens.color("surface.hover"),
        active_bg: tokens.color("surface.active"),
        fg: tokens.color("shell.control.text"),
        fg_muted: tokens.color("settings.text.muted"),
        neutral_100: tokens.color("color.neutral.100"),
        neutral_200: tokens.color("color.neutral.200"),
        neutral_300,
        neutral_500: tokens.color("color.neutral.500"),
        neutral_700: tokens.color("color.neutral.700"),
        neutral_900: tokens.color("color.neutral.900"),
        glass_bg: tokens.color("material.glass"),
        glass_bg_strong: tokens.color("material.glassStrong"),
        glass_border: tokens.color("material.glassBorder"),
        glass_shadow: tokens.shadows("material.glassShadow"),
        dialog_backdrop: hsla_from_rgb_u8(0, 0, 0, if is_dark { 0.48 } else { 0.35 }),
        dialog_radius: tokens.length("shape.dialogRadius", vp),
        toast_radius: tokens.length("shape.toastRadius", vp),
        search_radius: tokens.length("shape.searchRadius", vp),
        control_radius_sm: px(8.0),
        control_radius_md: tokens.length("shape.globalRadius", vp),
        control_radius_lg: px(12.0),
        switch_track: neutral_300,
        switch_track_active: primary,
        switch_thumb_bg: on_accent,
        switch_thumb_shadow: BoxShadow {
            color: hsla_from_rgb_u8(0, 0, 0, 0.12),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(3.0),
            spread_radius: px(0.0),
            inset: false,
        },
        player_progress_track: tokens.color("playback.progress.track"),
        player_progress_fill: progress_fill,
        player_progress_height: tokens.length("playback.progress.height", vp),
        scrollbar_thumb,
        scrollbar_thumb_hover,
        font_family,
        font_size_body: tokens.length("typography.bodySize", vp),
    }
}

fn default_token_str(def: &ThemeTokenDefinition, tone: ThemeTone) -> &'static str {
    match tone {
        ThemeTone::PureWhite => def.default_pure_white,
        ThemeTone::Dark => def.default_dark,
    }
}

fn parse_token_value(
    def: &ThemeTokenDefinition,
    raw: &str,
    tone: ThemeTone,
    fallback_color: Hsla,
) -> ResolvedTokenValue {
    match def.kind {
        ThemeTokenKind::Color => {
            let color = parse_css_color(raw)
                .or_else(|| parse_css_color(default_token_str(def, tone)))
                .unwrap_or(fallback_color);
            ResolvedTokenValue::Color(color)
        }
        ThemeTokenKind::Length => {
            let resolved_px = parse_css_length_px(raw, DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX)
                .or_else(|| {
                    parse_css_length_px(
                        default_token_str(def, tone),
                        DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX,
                    )
                })
                .unwrap_or(0.0);
            ResolvedTokenValue::Length {
                raw: SharedString::from(raw.trim().to_string()),
                px: resolved_px,
            }
        }
        ThemeTokenKind::Number => {
            let (value, is_percent) = parse_css_number(raw)
                .or_else(|| parse_css_number(default_token_str(def, tone)))
                .unwrap_or((0.0, false));
            ResolvedTokenValue::Number {
                raw: SharedString::from(raw.trim().to_string()),
                value,
                is_percent,
            }
        }
        ThemeTokenKind::Font => ResolvedTokenValue::Font(parse_css_font_stack(raw)),
        ThemeTokenKind::Shadow => ResolvedTokenValue::Shadow(parse_css_shadows(raw)),
        ThemeTokenKind::Gradient => {
            let gradient = parse_css_gradient(raw)
                .or_else(|| parse_css_gradient(default_token_str(def, tone)))
                .unwrap_or_else(|| ResolvedGradient {
                    angle_deg: 180.0,
                    stops: vec![GradientStop {
                        color: fallback_color,
                        position: 0.0,
                    }],
                });
            ResolvedTokenValue::Gradient(gradient)
        }
        ThemeTokenKind::Filter => ResolvedTokenValue::Filter(parse_css_filter(raw)),
        ThemeTokenKind::Easing => ResolvedTokenValue::Easing(parse_css_easing(raw)),
        ThemeTokenKind::Enum | ThemeTokenKind::Raw => {
            ResolvedTokenValue::Raw(SharedString::from(raw.trim().to_string()))
        }
    }
}

/// Parses a CSS color literal (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`,
/// `hsl()`, `hsla()`, `transparent`, `currentColor`) into a GPUI [`Hsla`].
pub fn parse_css_color(value: &str) -> Option<Hsla> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("transparent") {
        return Some(Hsla::transparent_black());
    }
    if trimmed.eq_ignore_ascii_case("currentcolor") {
        return Some(Hsla::white());
    }
    let rgb = parse_theme_rgb(trimmed)?;
    Some(
        Rgba {
            r: (rgb.r / 255.0).clamp(0.0, 1.0) as f32,
            g: (rgb.g / 255.0).clamp(0.0, 1.0) as f32,
            b: (rgb.b / 255.0).clamp(0.0, 1.0) as f32,
            a: rgb.a.clamp(0.0, 1.0) as f32,
        }
        .into(),
    )
}

/// Parses CSS length expressions including `px`, `rem`, `em`, `%`, `vw`, and `clamp(min, val, max)`.
pub fn parse_css_length_px(raw: &str, viewport_width_px: f32) -> Option<f32> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s == "0" {
        return Some(0.0);
    }
    if let Some(inner) = s
        .strip_prefix("clamp(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let args = split_top_level_commas(inner);
        if args.len() == 3 {
            let min_v = parse_css_length_px(&args[0], viewport_width_px)?;
            let pref_v = parse_css_length_px(&args[1], viewport_width_px)?;
            let max_v = parse_css_length_px(&args[2], viewport_width_px)?;
            return Some(pref_v.clamp(min_v, max_v));
        }
    }
    let lower = s.to_ascii_lowercase();
    if let Some(n) = lower.strip_suffix("px") {
        return n.trim().parse::<f32>().ok();
    }
    if let Some(n) = lower.strip_suffix("rem") {
        return n.trim().parse::<f32>().ok().map(|v| v * 14.0);
    }
    if let Some(n) = lower.strip_suffix("em") {
        return n.trim().parse::<f32>().ok().map(|v| v * 14.0);
    }
    if let Some(n) = lower.strip_suffix("vw") {
        return n
            .trim()
            .parse::<f32>()
            .ok()
            .map(|v| v * 0.01 * viewport_width_px);
    }
    if let Some(n) = lower.strip_suffix('%') {
        return n.trim().parse::<f32>().ok();
    }
    lower.parse::<f32>().ok()
}

/// Parses a numeric/percentage/angle/duration token into `(numeric_value, is_percent)`.
pub fn parse_css_number(raw: &str) -> Option<(f32, bool)> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(n) = s.strip_suffix('%') {
        return n.trim().parse::<f32>().ok().map(|v| (v, true));
    }
    for suffix in ["deg", "ms", "s", "px"] {
        if let Some(n) = s.strip_suffix(suffix) {
            return n.trim().parse::<f32>().ok().map(|v| {
                let scaled = if suffix == "ms" { v * 0.001 } else { v };
                (scaled, false)
            });
        }
    }
    s.parse::<f32>().ok().map(|v| (v, false))
}

/// Parses a comma-separated CSS `font-family` stack, trimming surrounding quotes.
pub fn parse_css_font_stack(raw: &str) -> Vec<SharedString> {
    split_top_level_commas(raw)
        .into_iter()
        .map(|part| {
            let trimmed = part.trim().trim_matches('\'').trim_matches('"').trim();
            SharedString::from(trimmed.to_string())
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// Settings material from the active skin, with the fixed renderer's base.css values.
pub(crate) fn settings_shadow(theme: Option<&ActiveThemeState>, dark: bool, panel: bool) -> Vec<BoxShadow> {
    let token = if panel { "--te-settings-shadow" } else { "--te-settings-shadow-soft" };
    if let Some(t) = theme && t.tokens.get(token).is_some() { return t.tokens.shadows(token); }
    let ink = if dark { gpui::Hsla::black() } else { gpui::rgb(0x0f172a).into() };
    vec![BoxShadow {
        color: ink.opacity(if dark { if panel { 0.28 } else { 0.22 } } else { 0.04 }),
        offset: gpui::point(gpui::px(0.), gpui::px(if panel { 2. } else { 1. })),
        blur_radius: gpui::px(if panel { 16. } else { 4. }), spread_radius: gpui::px(0.), inset: false,
    }]
}

/// Parses one or more comma-separated CSS `box-shadow` layers into GPUI [`BoxShadow`] structs.
pub fn parse_css_shadows(raw: &str) -> Vec<BoxShadow> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }

    split_top_level_commas(trimmed)
        .into_iter()
        .filter_map(|layer| parse_single_box_shadow(&layer))
        .collect()
}

fn parse_single_box_shadow(raw: &str) -> Option<BoxShadow> {
    let tokens = split_css_tokens_preserving_parens(raw);
    let mut inset = false;
    let mut lengths = Vec::with_capacity(4);
    let mut color = None;

    for tok in tokens {
        if tok.eq_ignore_ascii_case("inset") {
            inset = true;
            continue;
        }
        if color.is_none()
            && (tok.starts_with('#')
                || tok.contains('(')
                || tok.eq_ignore_ascii_case("transparent"))
        {
            if let Some(c) = parse_css_color(&tok) {
                color = Some(c);
                continue;
            }
        }
        if let Some(len) = parse_css_length_px(&tok, DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX) {
            lengths.push(len);
        }
    }

    if lengths.len() < 2 {
        return None;
    }

    Some(BoxShadow {
        color: color.unwrap_or_else(|| hsla_from_rgb_u8(0, 0, 0, 0.25)),
        offset: point(px(lengths[0]), px(lengths[1])),
        blur_radius: px(lengths.get(2).copied().unwrap_or(0.0).max(0.0)),
        spread_radius: px(lengths.get(3).copied().unwrap_or(0.0)),
        inset,
    })
}

/// Parses CSS `linear-gradient(...)` expressions with angle/direction and arbitrary color stops.
pub fn parse_css_gradient(raw: &str) -> Option<ResolvedGradient> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let start = lower.find("linear-gradient(")?;
    let rest = &trimmed[start + "linear-gradient(".len()..];
    let inner = rest.strip_suffix(')').unwrap_or(rest);
    let parts = split_top_level_commas(inner);
    if parts.is_empty() {
        return None;
    }

    let mut angle_deg = 180.0_f32;
    let mut idx = 0_usize;

    let first_lower = parts[0].trim().to_ascii_lowercase();
    if let Some(deg_str) = first_lower.strip_suffix("deg") {
        if let Ok(deg) = deg_str.trim().parse::<f32>() {
            angle_deg = deg;
            idx = 1;
        }
    } else if let Some(dir) = parse_gradient_direction(&first_lower) {
        angle_deg = dir;
        idx = 1;
    }

    let raw_stops = &parts[idx..];
    if raw_stops.is_empty() {
        return None;
    }

    let mut stops = Vec::with_capacity(raw_stops.len());
    for (i, stop_str) in raw_stops.iter().enumerate() {
        let stop_tokens = split_css_tokens_preserving_parens(stop_str);
        if stop_tokens.is_empty() {
            continue;
        }
        let color = parse_css_color(&stop_tokens[0])?;
        let explicit_pos = stop_tokens.get(1).and_then(|pos| {
            let p = pos.trim();
            if let Some(pct) = p.strip_suffix('%') {
                pct.trim()
                    .parse::<f32>()
                    .ok()
                    .map(|v| (v * 0.01).clamp(0.0, 1.0))
            } else {
                p.parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0))
            }
        });
        let pos = explicit_pos.unwrap_or_else(|| {
            if raw_stops.len() <= 1 {
                0.0
            } else {
                i as f32 / (raw_stops.len() - 1) as f32
            }
        });
        stops.push(GradientStop {
            color,
            position: pos,
        });
    }

    if stops.is_empty() {
        None
    } else {
        Some(ResolvedGradient { angle_deg, stops })
    }
}

fn parse_gradient_direction(dir: &str) -> Option<f32> {
    match dir.trim() {
        "to top" => Some(0.0),
        "to top right" | "to right top" => Some(45.0),
        "to right" => Some(90.0),
        "to bottom right" | "to right bottom" => Some(135.0),
        "to bottom" => Some(180.0),
        "to bottom left" | "to left bottom" => Some(225.0),
        "to left" => Some(270.0),
        "to top left" | "to left top" => Some(315.0),
        _ => None,
    }
}

/// Parses CSS `filter` string containing `blur(...)`, `saturate(...)`, and `brightness(...)`.
pub fn parse_css_filter(raw: &str) -> ResolvedFilter {
    if let Some([blur_px,saturate,brightness])=twilight_theme::native_style::native_backdrop_channels(raw){
        return ResolvedFilter{blur_px,saturate,brightness};
    }
    let mut filter = ResolvedFilter::default();
    if raw.trim().eq_ignore_ascii_case("none") {
        return filter;
    }
    for tok in split_css_tokens_preserving_parens(raw) {
        let lower = tok.to_ascii_lowercase();
        if let Some(arg) = lower
            .strip_prefix("blur(")
            .and_then(|r| r.strip_suffix(')'))
        {
            if let Some(v) = parse_css_length_px(arg, DEFAULT_REFERENCE_VIEWPORT_WIDTH_PX) {
                filter.blur_px = v.max(0.0);
            }
        } else if let Some(arg) = lower
            .strip_prefix("saturate(")
            .and_then(|r| r.strip_suffix(')'))
        {
            if let Some((v, pct)) = parse_css_number(arg) {
                filter.saturate = if pct { v * 0.01 } else { v };
            }
        } else if let Some(arg) = lower
            .strip_prefix("brightness(")
            .and_then(|r| r.strip_suffix(')'))
        {
            if let Some((v, pct)) = parse_css_number(arg) {
                filter.brightness = if pct { v * 0.01 } else { v };
            }
        }
    }
    filter
}

/// Parses CSS easing keywords and `cubic-bezier(x1, y1, x2, y2)`.
pub fn parse_css_easing(raw: &str) -> CubicBezier {
    let lower = raw.trim().to_ascii_lowercase();
    let keyword = match lower.as_str() {
        "linear" => Some([0., 0., 1., 1.]),
        "ease" => Some([0.25, 0.1, 0.25, 1.]),
        "ease-in" => Some([0.42, 0., 1., 1.]),
        "ease-out" => Some([0., 0., 0.58, 1.]),
        "ease-in-out" => Some([0.42, 0., 0.58, 1.]),
        _ => None,
    };
    if let Some([x1,y1,x2,y2]) = keyword { return CubicBezier{x1,y1,x2,y2}; }
    if let Some(inner) = lower
        .strip_prefix("cubic-bezier(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts = split_top_level_commas(inner);
        if parts.len() == 4 {
            if let (Ok(x1), Ok(y1), Ok(x2), Ok(y2)) = (
                parts[0].trim().parse::<f32>(),
                parts[1].trim().parse::<f32>(),
                parts[2].trim().parse::<f32>(),
                parts[3].trim().parse::<f32>(),
            ) {
                return CubicBezier { x1, y1, x2, y2 };
            }
        }
    }
    CubicBezier::default()
}

#[cfg(test)]
#[test]
fn css_named_easings_match_their_cubic_curves() {
    for (keyword, curve) in [
        ("linear", "cubic-bezier(0,0,1,1)"),
        ("ease", "cubic-bezier(.25,.1,.25,1)"),
        ("ease-in", "cubic-bezier(.42,0,1,1)"),
        ("ease-out", "cubic-bezier(0,0,.58,1)"),
        ("ease-in-out", "cubic-bezier(.42,0,.58,1)"),
    ] {
        for t in [0.1,0.25,0.5,0.8] {
            assert!((parse_css_easing(keyword).sample(t)-parse_css_easing(curve).sample(t)).abs()<0.00001,"{keyword} at {t}");
        }
    }
    assert!((parse_css_easing("ease").sample(40./260.)-0.1934).abs()<0.001);
}

fn split_top_level_commas(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;

    for (idx, ch) in input.char_indices() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    out.push(input[start..idx].trim().to_string());
                    start = idx + 1;
                }
                _ => {}
            },
        }
    }
    let tail = input[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn split_css_tokens_preserving_parens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut depth = 0_usize;

    for (idx, ch) in input.char_indices() {
        if ch == '(' {
            if start.is_none() {
                start = Some(idx);
            }
            depth += 1;
        } else if ch == ')' {
            depth = depth.saturating_sub(1);
        } else if ch.is_ascii_whitespace() && depth == 0 {
            if let Some(s) = start.take() {
                let tok = input[s..idx].trim();
                if !tok.is_empty() {
                    out.push(tok.to_string());
                }
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        let tok = input[s..].trim();
        if !tok.is_empty() {
            out.push(tok.to_string());
        }
    }
    out
}

#[inline]
pub fn hsla_from_rgb_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
    .into()
}

#[inline]
fn blend_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let ra: Rgba = a.into();
    let rb: Rgba = b.into();
    let u = t.clamp(0.0, 1.0);
    Rgba {
        r: ra.r + (rb.r - ra.r) * u,
        g: ra.g + (rb.g - ra.g) * u,
        b: ra.b + (rb.b - ra.b) * u,
        a: ra.a + (rb.a - ra.a) * u,
    }
    .into()
}

#[inline]
fn contrast_on_accent(accent: Hsla) -> Hsla {
    let rgb: Rgba = accent.into();
    let lum = 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
    if lum > 0.62 {
        hsla_from_rgb_u8(15, 23, 42, 1.0)
    } else {
        Hsla::white()
    }
}

#[cfg(test)]
mod theme_cx_m4_tests {
    use super::*;
    use twilight_theme::{compile_workshop_theme, create_workshop_template};

    #[test]
    fn nova_layout_follows_the_selected_preset_not_the_profile_name() {
        use BuiltInThemePresetId::{PaperLight, TwilightEchoDefault};
        let mut state = ActiveThemeState::default();
        assert!(state.supports_nova_layout());
        state.set_preset(PaperLight);
        assert!(!state.supports_nova_layout());

        let mut profile = twilight_theme::get_built_in_theme_preset(TwilightEchoDefault.as_str())
            .unwrap()
            .clone();
        profile.id = "user-edited".into();
        profile.name = "My colours".into();
        profile.source = Some(twilight_theme::ThemeProfileSource {
            kind: "builtin-preset".into(),
            preset_id: TwilightEchoDefault,
        });
        let selection = ThemeSelection::User { id: profile.id.clone() };
        state.set_profile(selection.clone(), None);
        assert!(!state.supports_nova_layout());
        state.set_profile(selection.clone(), Some(profile.clone()));
        assert!(state.supports_nova_layout());

        // An explicit source wins even when the base still has the default ID.
        profile.source.as_mut().unwrap().preset_id = PaperLight;
        state.set_profile(selection.clone(), Some(profile.clone()));
        assert!(!state.supports_nova_layout());
        profile.source = None;
        state.set_profile(selection.clone(), Some(profile.clone()));
        assert!(state.supports_nova_layout());
        profile.base_theme_id = PaperLight.as_str().into();
        state.set_profile(selection, Some(profile));
        assert!(!state.supports_nova_layout());
    }

    #[test]
    fn nova_resolves_legacy_navigation_art_by_tone_and_clears_it_on_reset() {
        use crate::workspaces::settings_workspace::SettingsSectionKey as Key;
        let mut project = create_workshop_template("ws-icons", "minimal").unwrap();
        let light = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
        let dark = format!("{light}{}", "A".repeat(65536));
        project.base.css = format!(
            ".side-menu [data-theme-icon-slot='navigation.home'] {{ background-image: var(--icon, url('{light}')); }}
             html[data-theme='dark'] .side-menu [data-theme-icon-slot='navigation.home'] {{ background-image: url('{dark}'); }}
             .settings-preview-nav > .preview-nav-item > .pi-window-maximize::after {{ background-image: url('{light}'); }}
             html .home .feature-card .feature-backdrop::before {{ background-image: url('{dark}'); }}"
        );
        let mut state = ActiveThemeState::default();
        state.selection = ThemeSelection::Plugin {
            plugin_id: format!("com.twilightecho.theme.user-{}", project.id), theme_id: "custom".into(),
        };
        state.workshop_runtime = WorkshopRuntimeState::from_project(&project, false);
        state.recompute_for_edition(false);
        let home = |state: &ActiveThemeState| state.custom_icon_url(ThemeIconSlot::NavigationHome, "");
        state.set_mode(ThemeMode::Light, false);
        assert_eq!(home(&state).as_deref(), Some(light));
        assert!(state.settings_navigation_image(Key::Lyrics).is_some());
        assert!(state.settings_navigation_image(Key::General).is_none());
        let feature = state.home_feature_image().unwrap();
        state.set_mode(ThemeMode::Dark, false);
        assert_eq!(home(&state).as_deref(), Some(dark.as_str()));
        assert!(std::sync::Arc::ptr_eq(&feature, &state.home_feature_image().unwrap()));
        state.set_preset(BuiltInThemePresetId::TwilightEchoDefault);
        assert!(home(&state).is_none());
        assert!(state.home_feature_image().is_none());
        assert!(state.settings_navigation_image(Key::Lyrics).is_none());
        assert!(state.native_asset_url("te-inline:0").is_none());
    }

    #[test]
    fn nova_layout_scopes_installed_workshop_to_playback_across_edition_changes() {
        let mut project = create_workshop_template("ws-scoped", "glass").unwrap();
        project.tokens.dark.insert("color.primary.500".into(), "#12ab89".into());
        project.tokens.pure_white.insert("color.primary.500".into(), "#1276ab".into());
        let mut state = ActiveThemeState::default();
        state.selection = ThemeSelection::Plugin {
            plugin_id: format!("com.twilightecho.theme.user-{}", project.id), theme_id: "custom".into(),
        };
        state.workshop_runtime = WorkshopRuntimeState::from_project(&project, false);
        state.recompute_for_edition(false);
        assert!(state.supports_nova_layout());
        assert!(state.effective_shell_layout().is_none());
        assert!(crate::native_style_scope::StyleContext::from_theme(&state).is_none());
        assert_ne!(state.runtime.tokens["color.primary.500"], "#12ab89");
        assert_eq!(state.playback_theme().runtime.tokens["color.primary.500"], "#12ab89");
        state.set_mode(ThemeMode::Light, false);
        assert_eq!(state.playback_theme().runtime.tokens["color.primary.500"], "#1276ab");
        state.recompute_for_edition(true);
        assert!(state.workshop_runtime.is_some());
        assert_eq!(state.runtime.tokens["color.primary.500"], "#1276ab");
        state.recompute_for_edition(false);
        assert!(state.workshop_runtime.is_none());
        assert!(state.playback_theme().workshop_runtime.is_some());
        state.set_preset(BuiltInThemePresetId::TwilightEchoDefault);
        assert!(state.playback_theme().workshop_runtime.is_none());
    }

    #[test]
    fn nova_layout_excludes_stale_profiles_plugins_and_workshop_overlays() {
        let mut state = ActiveThemeState::default();
        let project = create_workshop_template("ws-nova", "glass").unwrap();
        for preview in [true, false] {
            let overlay = WorkshopRuntimeState::from_project(&project, preview).unwrap();
            state.set_workshop_runtime(Some(overlay));
            assert!(!state.supports_nova_layout());
        }
        state.set_workshop_runtime(None);
        assert!(state.supports_nova_layout());
        let profile = twilight_theme::get_built_in_theme_preset(twilight_theme::TWILIGHT_DEFAULT_THEME_ID)
            .unwrap()
            .clone();
        state.set_profile(ThemeSelection::User { id: "another".into() }, Some(profile.clone()));
        assert!(!state.supports_nova_layout());
        state.set_profile(ThemeSelection::Plugin {
            plugin_id: "example".into(),
            theme_id: "custom".into(),
        }, Some(profile));
        assert!(!state.supports_nova_layout());
    }

    #[test]
    fn liquid_glass_chrome_separates_controls_from_navigation() {
        let mut theme = ActiveThemeState::default();
        theme.liquid_glass.navigation_enabled = true;
        assert!(!theme.floating_controls_glass());
        theme.liquid_glass.playbar_enabled = true;
        assert!(theme.floating_controls_glass());
        theme.surface_material = SurfaceMaterial::Transparent;
        assert!(!theme.floating_controls_glass());
        theme.surface_material = SurfaceMaterial::LiquidGlass;
        theme.liquid_glass.playbar_enabled = false;
        assert!(theme.floating_controls_glass());
    }

    #[test]
    fn liquid_glass_chrome_keeps_its_foreground_tone_and_shared_optics() {
        let mut theme = ActiveThemeState::default();
        theme.liquid_glass.adaptive_tone = true;
        theme.runtime.css_variables.insert("--te-lg-context-luminance".into(), "0.02".into());
        for tone in [MaterialTone::Light, MaterialTone::Dark] {
            let p = ActiveThemeState::chrome_glass_params(Some(&theme), tone, true, None);
            assert_eq!(p.variant, twilight_gpu_fx::LiquidGlassVariant::Floating);
            assert_eq!(p.settings.effective_tone(p.app_tone, p.sampled_luminance), tone);
            assert_eq!(p.settings.light.blur_amount, theme.liquid_glass.light.blur_amount as f32);
        }
        assert!(theme.liquid_glass_surface_params(Default::default(), None).settings.adaptive_tone);
    }

    #[test]
    fn liquid_glass_chrome_respects_explicit_materials_and_pigment() {
        use ComponentMaterialMode as Mode;
        let theme = ActiveThemeState::default();
        let mut nav = theme.layer_for(AppearanceLayerScope::Navigation);
        for mode in [Mode::Theme, Mode::Solid, Mode::Frosted, Mode::LiquidGlass] {
            nav.material_mode = mode;
            assert_eq!(nav.uses_liquid_glass(false), mode == Mode::LiquidGlass);
            assert_eq!(nav.uses_liquid_glass(true), matches!(mode, Mode::Theme | Mode::LiquidGlass));
        }
        let material = &mut nav.raw.material;
        material.mode = Mode::LiquidGlass;
        material.opacity = 50.;
        material.refraction = 4.;
        material.blur = 0.;
        let resolve = |m: &twilight_theme::ComponentMaterialSettings| {
            ActiveThemeState::chrome_glass_params(Some(&theme), MaterialTone::Light, true, Some(m))
        };
        let auto = resolve(material);
        assert_eq!(auto.settings.light.tint_opacity, 8.);
        assert_eq!(auto.settings.light.displacement_scale, 50.);
        assert_eq!(auto.settings.light.blur_amount, 0.);
        material.color_source = twilight_theme::ComponentMaterialColorSource::Custom;
        material.color = "#00ff00".into();
        let custom = resolve(material);
        assert_eq!(custom.tint_override, Some([0., 1., 0.]));
        assert_eq!(custom.settings.light.tint_opacity, 50.);
    }

    #[test]
    fn player_artwork_takes_precedence_over_inherited_colors_only() {
        let mut state = ActiveThemeState::default();
        assert_eq!(state.now_playing_background, "blur");
        state.app_background.global.light = "#f5f3ff".into();
        state.app_background.global.customized = Some(true);
        let player = Some(AppBackgroundPage::Player);
        for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
            state.tone = tone;
            for mode in ["fluid", "blur"] {
                state.now_playing_background = mode.into();
                let bg = state.resolved_page_background(player);
                assert!(!bg.custom_background && !bg.color_override && !bg.image_override);
                assert!(state.resolved_page_background(Some(AppBackgroundPage::Local)).custom_background);
            }
            state.now_playing_background = "solid".into();
            assert!(state.resolved_page_background(player).custom_background);
        }
        state.runtime.modes.player.get_or_insert_with(Default::default).backdrop = Some(ThemePlayerBackdrop::Fluid);
        assert_eq!(state.player_backdrop(), ThemePlayerBackdrop::Fluid);
        assert!(!state.resolved_page_background(player).custom_background);
        state.app_background.global.kind = twilight_theme::AppBackgroundKind::Image;
        state.app_background.global.image = "background://cover.jpg".into();
        assert!(state.resolved_page_background(player).has_image);
        state.app_background.pages.get_mut(&AppBackgroundPage::Player).unwrap().inherit = false;
        assert!(state.resolved_page_background(player).color_override);
    }

    #[test]
    fn active_theme_state_honors_app_font_stack_and_card_overrides() {
        let mut state = ActiveThemeState::default();
        state.set_font_settings("local:Sarasa Mono SC", AppFontRendering::Crisp);
        assert_eq!(state.palette.font_family.as_ref(), "Sarasa Mono SC");
        assert!(
            state
                .runtime
                .css_variables
                .get("--te-font-sans")
                .is_some_and(|v| v.contains("Sarasa Mono SC"))
        );

        state.set_font_settings("lxgw", AppFontRendering::Smooth);
        assert_eq!(state.palette.font_family.as_ref(), "LXGW WenKai");

        let mut card = CardAppearanceSettings::default();
        card.enabled = true;
        card.dark.background_color = "#102030".into();
        card.dark.background_opacity = 50.0;
        card.dark.border_radius = 22.0;
        state.set_card_appearance(card);
        assert_eq!(
            state
                .runtime
                .tokens
                .get("shape.cardRadius")
                .map(String::as_str),
            Some("22px")
        );
        assert!(state.resolved_card_theme().is_some());
    }

    #[test]
    fn media_root_overlay_preserves_host_palette_and_is_reversible_from_source() {
        let mut project=create_workshop_template("ws-media", "glass").unwrap();
        project.css="html:root{--media-bg:#edf5f5;--te-app-bg:var(--media-bg)!important}@media(max-width:800px){html:root{--media-bg:#ee7187}}".into();
        let mut source=ActiveThemeState::default();
        source.set_workshop_runtime(WorkshopRuntimeState::from_project(&project,true));
        // A console can select a host-local tone and geometry independently.
        source.tone=ThemeTone::PureWhite;
        source.palette.tone=ThemeTone::PureWhite;
        source.palette.control_radius_sm=px(2.);
        source.palette.primary=gpui::rgb(0xb56834).into();
        source.runtime.tokens.insert("settings.text.primary".into(),"#232722".into());
        let mut narrow=source.clone();
        narrow.apply_media_environment(twilight_theme::native_style::MediaEnvironment::viewport(640.,760.));
        assert_eq!(narrow.runtime.tokens["surface.app"],"#ee7187");
        assert_eq!(narrow.palette.app_bg,Hsla::from(gpui::rgb(0xee7187)));
        assert_eq!(narrow.tone,ThemeTone::PureWhite);
        assert_eq!(narrow.palette.control_radius_sm,px(2.));
        assert_eq!(narrow.palette.primary,source.palette.primary);
        assert_eq!(narrow.runtime.tokens["settings.text.primary"],"#232722");
        let mut wide=source.clone();
        wide.apply_media_environment(twilight_theme::native_style::MediaEnvironment::viewport(1600.,760.));
        assert_eq!(wide.runtime.tokens["surface.app"],"#edf5f5");
        assert_eq!(source.runtime.tokens["surface.app"],"#edf5f5");
        assert_eq!(source.media_revision,narrow.media_revision);
    }

    #[test]
    fn active_theme_state_applies_workshop_runtime_tokens_and_layers() {
        let mut project = create_workshop_template("ws-demo", "glass").expect("template");
        project
            .tokens
            .dark
            .insert("color.primary.500".into(), "#12ab89".into());
        let compiled = compile_workshop_theme(&project).expect("compile");
        let mut state = ActiveThemeState::default();
        state.set_workshop_runtime(Some(WorkshopRuntimeState {
            project_id: project.id.clone(),
            artwork: Default::default(),
            asset_data:Default::default(),native_stylesheet:twilight_theme::native_style::NativeStylesheet::parse_cached(&compiled.css).unwrap(),
            is_preview: true,
            compiled: compiled.into(),
            pure_white_layers: IndexMap::new(),
            dark_layers: IndexMap::new(),
            font_overrides: IndexMap::new(),
        }));
        assert_eq!(
            state
                .runtime
                .tokens
                .get("color.primary.500")
                .map(String::as_str),
            Some("#12ab89")
        );
        assert_eq!(state.ui_density.scale(), 1.0);
        state.set_ui_density(UiDensityMode::Compact);
        assert!(state.ui_density.scale() < 1.0);
    }

    #[test]
    fn builtin_studio_primary_override_is_not_clobbered_by_preference_accents() {
        let mut prof = twilight_theme::get_built_in_theme_preset("builtin:twilight-echo-default")
            .expect("builtin")
            .clone();
        prof.overrides
            .dark
            .insert("color.primary.500".into(), "#10b981".into());
        let mut state = ActiveThemeState::default();
        state.selection = ThemeSelection::Builtin {
            id: BuiltInThemePresetId::TwilightEchoDefault,
        };
        state.user_profile = Some(prof);
        state.preference_accents = Some(["blue".into(), "blue".into()]);
        state.recompute();
        assert_eq!(
            state
                .runtime
                .tokens
                .get("color.primary.500")
                .map(String::as_str),
            Some("#10b981")
        );

        state.window_transparency = WindowTransparencyFx {
            enabled: true,
            surface_opacity: 50.0,
            surface_blur: 12.0,
            card_opacity: 40.0,
            card_blur: 20.0,
        };
        state.recompute();
        assert!(state.palette.app_bg.a <= 0.51);
        assert!(state.palette.card_bg.a <= 0.41);
    }

    #[test]
    fn timed_tone_override_and_workshop_shell_layout_project_cleanly() {
        let mut state = ActiveThemeState::default();
        assert_eq!(state.tone, ThemeTone::Dark);
        state.timed_tone_override = Some(ThemeTone::PureWhite);
        state.recompute();
        assert_eq!(state.tone, ThemeTone::PureWhite);
        state.timed_tone_override = None;
        state.recompute();
        assert_eq!(state.tone, ThemeTone::Dark);

        let mut project = create_workshop_template("ws-layout", "glass").expect("template");
        let mut layout = twilight_theme::layout::ThemeShellLayout {
            navigation: Some(twilight_theme::ThemeShellNavigationMode::Hidden),
            desktop: twilight_theme::layout::ThemeShellGrid {
                columns: vec![
                    twilight_theme::ThemeShellTrackId::Standard,
                    twilight_theme::ThemeShellTrackId::Fill,
                ],
                rows: vec![
                    twilight_theme::ThemeShellTrackId::Standard,
                    twilight_theme::ThemeShellTrackId::Fill,
                    twilight_theme::ThemeShellTrackId::Standard,
                ],
                areas: vec![
                    vec![
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::TitleBar,
                        ),
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::TitleBar,
                        ),
                    ],
                    vec![
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::Navigation,
                        ),
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::Content,
                        ),
                    ],
                    vec![
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::PlayerBar,
                        ),
                        twilight_theme::ThemeShellGridArea::Slot(
                            twilight_theme::ThemeShellSlotId::PlayerBar,
                        ),
                    ],
                ],
            },
            compact: None,
        };
        layout.desktop.columns = vec![
            twilight_theme::ThemeShellTrackId::Fill,
            twilight_theme::ThemeShellTrackId::Standard,
        ];
        layout.desktop.areas[1] = vec![
            twilight_theme::ThemeShellGridArea::Slot(twilight_theme::ThemeShellSlotId::Content),
            twilight_theme::ThemeShellGridArea::Slot(twilight_theme::ThemeShellSlotId::Navigation),
        ];
        project.layout = Some(Some(layout));
        let compiled = compile_workshop_theme(&project).expect("compile layout");
        state.set_workshop_runtime(Some(WorkshopRuntimeState {
            project_id: project.id,
            artwork: Default::default(),
            asset_data:Default::default(),native_stylesheet:twilight_theme::native_style::NativeStylesheet::parse_cached(&compiled.css).unwrap(),
            is_preview: true,
            compiled: compiled.into(),
            pure_white_layers: IndexMap::new(),
            dark_layers: IndexMap::new(),
            font_overrides: IndexMap::new(),
        }));
        let resolved_layout = state
            .effective_shell_layout()
            .expect("effective shell layout");
        assert_eq!(
            resolved_layout.navigation,
            Some(twilight_theme::ThemeShellNavigationMode::Hidden)
        );
    }
}
