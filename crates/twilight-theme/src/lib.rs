//! Twilight Echo Theme, Appearance, Liquid Glass, Workshop, and `.tep` archive engine.

pub mod appearance;
pub mod archive;
pub mod assets;
pub mod color;
pub mod css;
pub mod native_css;
pub mod native_style;
pub mod error;
pub mod layout;
pub mod modes;
pub mod nova_look;
pub mod presets;
pub mod tokens;
pub mod workshop;
pub mod workshop_base;

pub use appearance::{
    APPEARANCE_LAYER_SCOPES, AppBackgroundColorPair, AppBackgroundEffect,
    AppBackgroundImagePalette, AppBackgroundKind, AppBackgroundPage, AppBackgroundPageOverride,
    AppBackgroundSettings, AppearanceBodyLayer, AppearanceControlLayers, AppearanceDraft,
    AppearanceEffectLayer, AppearanceEffectMotion, AppearanceLayerScope, AppearanceLayerTone,
    AppearanceLayersSettings, AppearancePreset, AppearanceScopeTones, AppearanceSkinLayer,
    BackgroundEffectTheme, BackgroundTextTone, CardAppearanceSettings, CardAppearanceTheme,
    CardHoverEffect, CardShadowStrength, ComponentMaterialColorSource, ComponentMaterialMode,
    ComponentMaterialSettings, DEFAULT_LIQUID_GLASS_DARK, DEFAULT_LIQUID_GLASS_LIGHT,
    LIQUID_GLASS_BOUNDS, LIQUID_GLASS_SPECULAR_MAP_CEILING, LIQUID_GLASS_TRANSMISSION_DARK,
    LIQUID_GLASS_TRANSMISSION_LIGHT, LayerPlacement, LiquidGlassChannelScales, LiquidGlassCoverage,
    LiquidGlassHomeCardsSettings, LiquidGlassSettings, LiquidGlassTheme, LiquidGlassTone,
    LiquidGlassTransmissionProfile, MIN_READING_FADE, MaterialContext, MaterialRole,
    ResolvedBackgroundAppearance, ResolvedBackgroundPalette, SkinFitMode, SkinFrameInsets,
    SurfaceMaterial, TransparentAppearanceRecipe, apply_appearance_preset, background_blur_tier,
    background_css_variables, background_display_url, card_css_variables,
    clamp_liquid_glass_settings, default_appearance_layers, displacement_scale_for_radius,
    extract_image_palette_from_rgba, functional_liquid_glass_settings, liquid_glass_css_variables,
    liquid_glass_expanded_css_variables, liquid_glass_home_card_css_variables,
    liquid_glass_transmission, liquid_rel, normalize_app_background_settings,
    normalize_appearance_layers_json, normalize_appearance_layers_settings,
    normalize_background_effect, normalize_card_appearance_settings, normalize_liquid_glass_json,
    reading_material_treatment, recommend_transparent_appearance, resolve_aberration_blur,
    resolve_background, resolve_background_appearance, resolve_background_palette,
    resolve_channel_scales, resolve_expanded_liquid_glass_theme, resolve_liquid_glass_tone,
    resolve_material_mode, resolve_specular_map_strength, rounded_rect_sdf,
};
pub use archive::{
    MAX_ARCHIVE_JSON_DEPTH, MAX_PLUGIN_ENTRY_BYTES, MAX_PLUGIN_ENTRY_PATH_LENGTH,
    MAX_PLUGIN_EXTRACTED_BYTES, MAX_PLUGIN_PACKAGE_BYTES, MAX_PLUGIN_PACKAGE_FILES,
    MAX_THEME_ARCHIVE_BYTES, MAX_THEME_ARCHIVE_FILES, MAX_THEME_EXTRACTED_BYTES,
    MAX_THEME_JSON_BYTES, ParsedTepThemeContribution, ParsedTepThemePackage, ParsedThemeArchive,
    PluginManifestSummary, inspect_tep_archive_bytes, parse_tep_theme_package,
    parse_theme_archive_bytes, preflight_theme_archive_bytes, write_theme_archive_bytes,
    write_workshop_tep_archive,
};
pub use assets::{
    THEME_ASSET_EXTENSIONS, ThemeAssetType, is_supported_asset_extension, is_theme_image_source,
    is_valid_asset_magic_bytes, is_valid_woff2_container,
};
pub use color::{
    CONTRAST_GUARD_PAIRS, ContrastDiagnostic, ContrastGuardMode, ThemeRgbColor, ThemeTone,
    composite_theme_color, create_theme_accent_token_overrides, ensure_theme_text_contrast,
    evaluate_contrast_guard, is_theme_color, mix_theme_colors, parse_theme_rgb,
    theme_contrast_ratio, theme_relative_luminance, theme_rgb_to_hex,
};
pub use nova_look::{
    MAX_NOVA_LOOK_PRESETS, NOVA_FONT_HEI, NOVA_FONT_NUM, NOVA_FULL_WIDTH, NOVA_STOCK_WIDTH, NovaAccentSource, NovaColorPair, NovaLook,
    NovaLookPreset, NovaPuckStyle, NovaSidebarFill, built_in_nova_looks, normalize_nova_look_presets,
    nova_ranges,
};
pub use css::{
    CssDiagnostic, CssDiagnosticSeverity, CssDiagnosticSource, ExtractedDataUri, ExtractedThemeCss,
    diagnose_workshop_css, extract_theme_css,
};
pub use error::{ThemeError, ThemeResult};
pub use layout::{
    MAX_GRID_TRACKS, ResolvedThemeShellLayout, ShellSlotPlacement,
    THEME_SHELL_MANAGED_DATA_ATTRIBUTES, THEME_SHELL_SLOT_IDS, THEME_SHELL_TRACK_IDS,
    ThemeShellGrid, ThemeShellGridArea, ThemeShellLayout, ThemeShellNavigationMode,
    ThemeShellSlotId, ThemeShellTrackId, find_invalid_theme_shell_layout_fields,
    normalize_theme_shell_layout_json, theme_shell_layout_to_css_variables,
    theme_shell_layout_to_data_attributes,
};
pub use modes::{
    APP_ACCENT_COLORS, APP_FONT_FAMILIES, AppFontRendering, AppearanceModeSettings,
    ArtworkModeSettings, BUILT_IN_THEME_FONTS, BuiltInFontCategory, BuiltInThemeFont,
    DEFAULT_THEME_TONE_SCHEDULE, EqualizerModeSettings, IconModeSettings, LIGHT_FONT,
    LibraryModeSettings, NavigationModeSettings, PlayerModeSettings, THEME_ACCENT_PALETTE_DARK,
    THEME_ACCENT_PALETTE_PURE_WHITE, THEME_BACKGROUND_PALETTE_DARK,
    THEME_BACKGROUND_PALETTE_PURE_WHITE, THEME_ICON_SLOT_REGISTRY, THEME_MODE_DEFINITIONS,
    THEME_VISIBILITY_SLOT_IDS, ThemeAppearanceAccentSource, ThemeArtworkFrame, ThemeArtworkShadow,
    ThemeArtworkSpin, ThemeArtworkTransition, ThemeBackgroundTreatment, ThemeEffectsMode,
    ThemeEqualizerButtonStyle, ThemeEqualizerKnobIndicator, ThemeEqualizerPanelStyle,
    ThemeEqualizerSliderStyle, ThemeEqualizerSpectrumStyle, ThemeIconDomain, ThemeIconFamily,
    ThemeIconScale, ThemeIconSlot, ThemeIconSlotInfo, ThemeLibraryDensity, ThemeLibrarySelection,
    ThemeLibraryTitleOverlay, ThemeLyricAccent, ThemeModeDefinition, ThemeModes,
    ThemeNavigationLogo, ThemeNavigationStyle, ThemePaletteEntry, ThemePlayerBackdrop,
    ThemePlayerControls, ThemePlayerLayout, ThemePlayerLyricHighlight, ThemePlayerLyricsAlign,
    ThemePlayerProgressStyle, ThemePlayerStageAlign, ThemePlayerTimeStyle, ThemePlayerTitleAlign,
    ThemeTitleCase, ThemeTitleColorStyle, ThemeToneSchedule, ThemeToneScheduling,
    ThemeVisibilitySlotId, TypographyModeSettings, app_font_css_variables,
    app_font_rendering_css_variables, default_theme_modes, find_unsupported_theme_mode_ids,
    normalize_app_accent_color, normalize_app_font_family, normalize_app_font_rendering,
    normalize_theme_modes_json, normalize_theme_tone_schedule, resolve_app_accent_color,
    resolve_app_font_stack, resolve_scheduled_theme_tone, resolve_theme_icon_classes,
    resolve_theme_modes, theme_accent_palettes, theme_background_palettes,
    theme_modes_to_data_attributes,
};
pub use presets::{
    BUILT_IN_PRESET_SPECS, BUILT_IN_THEME_PRESET_IDS, BUILT_IN_THEME_PRESETS, BuiltInThemePresetId,
    MAX_THEME_PROFILE_HISTORY_BYTES, MAX_THEME_PROFILE_HISTORY_ENTRIES, MAX_USER_THEME_PROFILES,
    PlayerBarMode, PluginThemeRuntimeContract, STRUCTURED_PLUGIN_THEME_MODE_SCHEMA_VERSION,
    STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION, StructuredPluginTheme, StructuredPluginVariant,
    StructuredPluginVariants, THEME_ARCHIVE_SCHEMA_VERSION, THEME_LIBRARY_SCHEMA_VERSION,
    ThemeAssetBindings, ThemeAssetReference, ThemeDesktopLyricsDefaults, ThemeLibraryDocument,
    ThemeMiniPlayerDefaults, ThemeProfileHistoryEntry, ThemeProfileOverrides, ThemeProfileSource,
    ThemeProfileV1, ThemeProfileV2, ThemeSelection, ThemeWindowDefaults, ThemeWindowInheritance,
    explicit_playback_color_variables, get_built_in_theme_preset, is_built_in_theme_preset_id,
    limit_theme_profile_history, normalize_structured_plugin_theme_json,
    normalize_theme_assets_json, normalize_theme_profile_json,
    resolve_plugin_theme_runtime_contract, resolve_theme_icon_url, resolve_theme_player_bar_mode,
    resolve_theme_profile_modes, resolve_theme_profile_tokens,
    resolve_theme_profile_window_defaults, shared_player_bar_stylesheet,
    theme_managed_data_attributes, theme_profiles_have_same_editable_state,
};
pub use tokens::{
    THEME_DOCUMENT_SCHEMA_VERSION, THEME_PROFILE_SCHEMA_VERSION, THEME_TOKEN_DEFINITIONS,
    TWILIGHT_DEFAULT_THEME_ID, ThemeTokenAdaptive, ThemeTokenDefinition, ThemeTokenGroup,
    ThemeTokenKind, find_theme_token_by_css_var, get_theme_token_definition,
    normalize_theme_token_overrides, normalize_theme_token_overrides_json,
    normalize_theme_token_value, theme_tokens_to_css_variables, twilight_default_tokens,
};
pub use workshop::{
    MAX_EDITOR_CONTROLS, MAX_TEWORKSHOP_BYTES, MAX_WORKSHOP_ASSET_BYTES, MAX_WORKSHOP_ASSETS,
    ThemeEditorControl, ThemeEditorControlTargets, ThemeEditorControlType, ThemeEditorDescriptor,
    ToneDefaultValues, WORKSHOP_LAYER_LIMIT, WORKSHOP_SURFACES, WORKSHOP_TEMPLATE_IDS,
    WorkshopAsset, WorkshopBase, WorkshopCompiledTheme, WorkshopDiagnostic, WorkshopDiagnosticKind,
    WorkshopDiagnosticLocation, WorkshopDiagnosticReport, WorkshopEdgeInsets, WorkshopLastApplied,
    WorkshopLayer, WorkshopLayerAttachment, WorkshopLayerFit, WorkshopLayerKind,
    WorkshopLayerStateCondition, WorkshopProject, WorkshopRepairAction, WorkshopSurface,
    WorkshopToneLayers, WorkshopToneMaps, compile_workshop_layers, compile_workshop_project,
    compile_workshop_theme, create_workshop_template, diagnose_workshop_project,
    export_workshop_editor, is_workshop_project_json, normalize_theme_editor_json,
    parse_teworkshop_bytes, repair_workshop_diagnostic, validate_workshop_value,
    workshop_asset_references, workshop_control_key, workshop_diagnostic_report,
    workshop_image_slot_selector, workshop_runtime_attributes,
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// Backwards-compatible M0 theme preference mode (`light | dark | system`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    System,
}

impl ThemeMode {
    /// Resolves `ThemeMode` into concrete `ThemeTone` using `system_is_dark` when `System`.
    pub const fn resolve_tone(self, system_is_dark: bool) -> ThemeTone {
        match self {
            Self::Light => ThemeTone::PureWhite,
            Self::Dark => ThemeTone::Dark,
            Self::System => {
                if system_is_dark {
                    ThemeTone::Dark
                } else {
                    ThemeTone::PureWhite
                }
            }
        }
    }
}

/// Backwards-compatible M0 token overrides bag exported to `twilight-ui`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeTokenOverrides {
    pub mode: ThemeMode,
    pub tokens: IndexMap<String, String>,
}

impl ThemeTokenOverrides {
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Fully resolved runtime theme state ready for GPUI / DX11 / WGPU consumption.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedThemeRuntime {
    pub tone: ThemeTone,
    pub tokens: IndexMap<String, String>,
    pub css_variables: IndexMap<String, String>,
    pub modes: ThemeModes,
    pub data_attributes: IndexMap<String, String>,
    pub player_bar_mode: PlayerBarMode,
    pub window_defaults: ThemeWindowDefaults,
    pub contrast_diagnostics: Vec<ContrastDiagnostic>,
    pub liquid_glass_tone: LiquidGlassTone,
}

/// Resolves a complete runtime snapshot for a built-in preset or user profile at `tone`,
/// applying optional cover-accent adaptation and the active WCAG contrast guard.
pub fn resolve_theme_runtime(
    selection: &ThemeSelection,
    profile: Option<&ThemeProfileV2>,
    tone: ThemeTone,
    cover_accent_color: Option<&str>,
    liquid_glass: &LiquidGlassSettings,
) -> ResolvedThemeRuntime {
    let resolved_profile = match (profile, selection) {
        (Some(p), _) => Some(p),
        (None, ThemeSelection::Builtin { id }) => get_built_in_theme_preset(id.as_str()),
        _ => None,
    };

    let mut tokens = match resolved_profile {
        Some(p) => resolve_theme_profile_tokens(Some(p), tone),
        None => twilight_default_tokens(tone),
    };
    let modes = resolve_theme_profile_modes(resolved_profile);

    if modes.appearance.as_ref().and_then(|a| a.accent_source)
        == Some(ThemeAppearanceAccentSource::Cover)
    {
        if let Some(accent) = cover_accent_color {
            let bg = tokens
                .get("surface.app")
                .map(String::as_str)
                .unwrap_or_else(|| tone.default_canvas());
            let overrides = create_theme_accent_token_overrides(accent, tone, bg, true);
            for (k, v) in overrides {
                tokens.insert(k, v);
            }
        }
    }

    let contrast_mode = modes
        .appearance
        .as_ref()
        .and_then(|a| a.contrast_guard)
        .unwrap_or(ContrastGuardMode::Warn);
    let contrast_diagnostics = evaluate_contrast_guard(contrast_mode, &mut tokens);

    let css_variables = theme_tokens_to_css_variables(&tokens);
    let mut data_attributes = theme_modes_to_data_attributes(&modes);
    let player_bar_mode =
        resolve_theme_player_bar_mode(Some(selection), resolved_profile).unwrap_or_default();
    let window_defaults = resolve_theme_profile_window_defaults(resolved_profile);

    let preset_layout = match selection {
        ThemeSelection::Builtin { id } => id.layout_key(),
        ThemeSelection::User { .. } => resolved_profile
            .and_then(|p| p.source.as_ref())
            .map(|s| s.preset_id.layout_key())
            .unwrap_or("twilight-echo-default"),
        ThemeSelection::Plugin { .. } => "twilight-echo-default",
    };
    data_attributes.insert("data-te-preset-layout".into(), preset_layout.into());

    let lg_base_tone = match tone {
        ThemeTone::PureWhite => AppearanceLayerTone::Light,
        ThemeTone::Dark => AppearanceLayerTone::Dark,
    };
    let liquid_glass_tone = resolve_liquid_glass_tone(
        lg_base_tone,
        liquid_glass.over_light,
        liquid_glass.adaptive_tone,
        None,
    );

    ResolvedThemeRuntime {
        tone,
        tokens,
        css_variables,
        modes,
        data_attributes,
        player_bar_mode,
        window_defaults,
        contrast_diagnostics,
        liquid_glass_tone,
    }
}
