//! GPUI global theme runtime (`ActiveThemeState`), 168-token resolver, 7 presets,
//! appearance layer resolver (`7 scopes x 2 tones`), and reactive cover-accent engine.

use gpui::{
    App, Background, BorrowAppContext as _, BoxShadow, Global, Hsla, LinearColorStop, Pixels, Rgba,
    SharedString, linear_color_stop, linear_gradient, point, px,
};
use indexmap::IndexMap;
use twilight_gpu_fx::{LiquidGlassPointerState, LiquidGlassSurfaceParams, MaterialTone};
use twilight_theme::{
    AppearanceControlLayers, AppearanceEffectMotion, AppearanceLayerScope, AppearanceLayerTone,
    AppearanceLayersSettings, BuiltInThemePresetId, ComponentMaterialMode, LayerPlacement,
    LiquidGlassCoverage, LiquidGlassSettings, ResolvedThemeRuntime, SkinFitMode, SkinFrameInsets,
    THEME_TOKEN_DEFINITIONS, ThemeIconFamily, ThemeIconSlot, ThemeMode, ThemeProfileV2,
    ThemeSelection, ThemeTokenDefinition, ThemeTokenKind, ThemeTone, default_appearance_layers,
    parse_theme_rgb, resolve_theme_icon_url, resolve_theme_runtime,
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
    /// Converts 9-slice percentage insets (`0..45%`) into concrete pixels for an area of `(w, h)`.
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

/// GPUI global storing the active theme selection, tone, overrides, appearance layers, and parsed 168 tokens.
#[derive(Debug, Clone)]
pub struct ActiveThemeState {
    pub selection: ThemeSelection,
    pub user_profile: Option<ThemeProfileV2>,
    pub mode: ThemeMode,
    pub system_is_dark: bool,
    pub tone: ThemeTone,
    pub liquid_glass: LiquidGlassSettings,
    pub appearance_layers: AppearanceLayersSettings,
    pub cover_accent_color: Option<String>,
    pub runtime: ResolvedThemeRuntime,
    pub tokens: ResolvedThemeTokens,
    pub palette: BohrPalette,
}

impl Global for ActiveThemeState {}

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
        let palette = build_bohr_palette(&tokens);
        Self {
            selection,
            user_profile,
            mode,
            system_is_dark,
            tone,
            liquid_glass,
            appearance_layers,
            cover_accent_color,
            runtime,
            tokens,
            palette,
        }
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

    /// Mutates the global [`ActiveThemeState`] in place and keeps derived tokens & palette synchronized.
    pub fn update_global(cx: &mut App, update: impl FnOnce(&mut Self)) {
        if cx.try_global::<Self>().is_none() {
            cx.set_global(Self::default());
        }
        cx.update_global::<Self, _>(|state, _| {
            update(state);
            state.recompute();
        });
    }

    /// Switches to one of the 7 built-in presets and clears `user_profile`.
    pub fn set_preset(&mut self, preset_id: BuiltInThemePresetId) {
        self.selection = ThemeSelection::Builtin { id: preset_id };
        self.user_profile = None;
        self.recompute();
    }

    /// Switches to an arbitrary preset/user/plugin profile selection.
    pub fn set_profile(&mut self, selection: ThemeSelection, user_profile: Option<ThemeProfileV2>) {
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
    }

    /// Updates track/album dominant cover color (`#rrggbb`) and re-solves adaptive accent tokens.
    pub fn update_cover_accent(&mut self, cover_accent: Option<&str>) {
        self.cover_accent_color = cover_accent.map(str::to_string);
        self.recompute();
    }

    /// Recomputes `tone`, `runtime`, `tokens` (all 168), and `palette` from current fields.
    pub fn recompute(&mut self) {
        self.tone = self.mode.resolve_tone(self.system_is_dark);
        self.runtime = resolve_theme_runtime(
            &self.selection,
            self.user_profile.as_ref(),
            self.tone,
            self.cover_accent_color.as_deref(),
            &self.liquid_glass,
        );
        self.tokens = ResolvedThemeTokens::from_runtime_tokens(self.tone, &self.runtime.tokens);
        self.palette = build_bohr_palette(&self.tokens);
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

    /// Resolves any custom icon URL (`theme-asset://` or `data:`) bound to `slot` in the active profile.
    pub fn custom_icon_url(&self, slot: ThemeIconSlot, _asset_base_url: &str) -> Option<String> {
        let profile = self.user_profile.as_ref()?;
        let url = resolve_theme_icon_url(Some(profile), slot);
        if url.trim().is_empty() {
            None
        } else {
            Some(url)
        }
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
        let raw = self
            .appearance_layers
            .scopes
            .get(&scope)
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
            skin_image: SharedString::from(raw.skin.image.clone()),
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
            sampled_luminance,
            pointer,
            tint_override: None,
        }
    }
}

fn build_bohr_palette(tokens: &ResolvedThemeTokens) -> BohrPalette {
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

    let font_family = tokens
        .fonts("typography.sans")
        .first()
        .cloned()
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

/// Parses `cubic-bezier(x1, y1, x2, y2)` into [`CubicBezier`].
pub fn parse_css_easing(raw: &str) -> CubicBezier {
    let lower = raw.trim().to_ascii_lowercase();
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
