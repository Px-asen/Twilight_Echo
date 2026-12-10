//! Native GPUI feature workspaces built directly on top of `twilight-ui` primitives,
//! `twilight-theme`, and `twilight-gpu-fx` surfaces:
//! - [`dsp_workspace`]: `AudioWorkspaceView` (`DspRack` + 32-band `Equalizer` + OPRA + A/B Audition + OutputStage).
//! - [`appearance_workspace`]: `AppearancePageView` (`Adjust` + 12-part `Theme Studio` + native `Theme Workshop` + `BackgroundAppearanceCustomizer`).
//! - [`settings_workspace`]: `SettingsPageView` (12 sections + 6 legacy aliases + `SettingsQuickSetup` + `BridgeOutputPanel` + plugin `settings-form`).

pub mod appearance_workspace;
pub mod dsp_workspace;
pub mod settings_workspace;

use crate::controls::{
    BohrSelect, BohrSlider, BohrSwitch, BohrSwitchSize, EditableRangeValue, SelectOption,
};
use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use gpui::{
    App, Div, ElementId, FontWeight, Hsla, ParentElement, Pixels, SharedString, Styled, Window,
    div, px,
};

pub use appearance_workspace::{
    ALL_APPEARANCE_PARTS, ALL_STUDIO_DOMAINS, APPEARANCE_CAMERA_PITCH_MAX,
    APPEARANCE_CAMERA_PITCH_MIN, APPEARANCE_CAMERA_YAW_MAX, APPEARANCE_CAMERA_YAW_MIN,
    APPEARANCE_CAMERA_ZOOM_MAX, APPEARANCE_CAMERA_ZOOM_MIN, AppearanceCameraPose,
    AppearancePageView, AppearancePartId, AppearancePartMeta, AppearanceSurfaceProjection,
    AppearanceWorkspaceActions, AppearanceWorkspaceModel, AppearanceWorkspaceTab,
    BackgroundAppearanceCustomizer, BackgroundCustomizerActions, BackgroundCustomizerModel,
    ThemePreviewSurface, ThemeStudioDomain, ThemeWorkshopPageState, WORKSHOP_SIMPLE_GROUPS,
    build_studio_part_selector, is_simple_workshop_token, project_appearance_layers_2d,
    workshop_token_group,
};
pub use dsp_workspace::{
    AUDITION_MAX_TRUE_PEAK_DB, AUDITION_TOLERANCE_LU, AudioWorkspaceTab, AudioWorkspaceView,
    AuditionBranchView, BiquadCoefficients, ConvolverRoutingMode, ConvolverStateView,
    DEFAULT_EQ_10_FREQUENCIES, DEFAULT_EQ_32_FREQUENCIES, DSP_NODE_CATALOG, DspAuditionViewState,
    DspDitherMode, DspNodeCatalogEntry, DspNodeCategory, DspNodeKind, DspNodeView,
    DspOutputStageModel, DspOutputTargetRateMode, DspResamplerPhase, DspResamplerQuality,
    DspSceneRuleSummary, DspSceneSummary, DspWorkspaceActions, DspWorkspaceModel, EQ_GAIN_MAX_DB,
    EQ_GAIN_MIN_DB, EQ_MAX_BANDS, EQ_MAX_FREQ_HZ, EQ_MIN_FREQ_HZ, EqBandModel, EqFilterType,
    EqMode, EqPresetModel, EqResponsePoint, OpraProfileItem, StereoFieldView, Vst3ParameterView,
    Vst3PluginSlotSummary, builtin_eq_presets, compute_band_response, compute_biquad_coefficients,
    compute_composite_response, default_eq_bands_10, default_eq_bands_32, effective_eq_filter_type,
    filter_opra_profiles, freq_to_log_ratio, gain_to_unit_ratio, is_eq_band_active,
    log_ratio_to_freq, magnitude_db_at_frequency, move_dsp_node, sample_log_frequencies,
    unit_ratio_to_gain,
};
pub use settings_workspace::{
    ALL_SETTINGS_SECTIONS, BRIDGE_HOST_SAMPLE_RATES, BridgeOutputActions, BridgeOutputModel,
    BridgeOutputPanel, LEGACY_SETTINGS_TARGETS, LegacySettingsSection, MAX_PLUGIN_SETTINGS_FIELDS,
    MAX_PLUGIN_SETTINGS_OPTIONS, MAX_PLUGIN_SETTINGS_VALUE_LEN, PluginFieldKind,
    PluginSettingsField, PluginSettingsFormActions, PluginSettingsFormModel,
    PluginSettingsFormView, PluginSettingsOption, SettingsPageActions, SettingsPageModel,
    SettingsPageView, SettingsQuickSetup, SettingsQuickSetupActions, SettingsQuickSetupModel,
    SettingsSearchItem, SettingsSectionGroup, SettingsSectionInfo, SettingsSectionKey,
    normalize_plugin_settings_form, normalize_settings_section, search_settings_items,
};

/// Resolved palette subset shared cleanly across workspace panels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WorkspacePalette {
    pub is_dark: bool,
    pub bg: Hsla,
    pub card_bg: Hsla,
    pub card_border: Hsla,
    pub fg: Hsla,
    pub fg_muted: Hsla,
    pub primary: Hsla,
    pub primary_soft: Hsla,
    pub hover_bg: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub radius_md: Pixels,
    pub radius_lg: Pixels,
}

pub(crate) fn workspace_palette(cx: &App) -> WorkspacePalette {
    resolve_workspace_palette(ActiveThemeState::try_global(cx))
}

pub(crate) fn workspace_palette_for_window(window: &gpui::Window, cx: &App) -> WorkspacePalette {
    resolve_workspace_palette(ActiveThemeState::for_window(window, cx))
}

fn resolve_workspace_palette(theme: Option<&ActiveThemeState>) -> WorkspacePalette {
    if let Some(theme) = theme {
        let p = &theme.palette;
        WorkspacePalette {
            is_dark: theme.tone == twilight_theme::ThemeTone::Dark,
            bg: p.app_bg,
            card_bg: p.card_bg,
            card_border: p.card_border,
            fg: p.fg,
            fg_muted: p.fg_muted,
            primary: p.primary,
            primary_soft: p.primary_soft,
            hover_bg: p.hover_bg,
            danger: hsla_from_rgb_u8(239, 68, 68, 1.0),
            success: hsla_from_rgb_u8(16, 185, 129, 1.0),
            warning: hsla_from_rgb_u8(245, 158, 11, 1.0),
            radius_md: p.control_radius_md,
            radius_lg: p.control_radius_lg,
        }
    } else {
        WorkspacePalette {
            is_dark: true,
            bg: hsla_from_rgb_u8(20, 22, 27, 1.0),
            card_bg: hsla_from_rgb_u8(30, 33, 40, 0.92),
            card_border: Hsla::white().opacity(0.12),
            fg: Hsla::white(),
            fg_muted: Hsla::white().opacity(0.62),
            primary: hsla_from_rgb_u8(59, 130, 246, 1.0),
            primary_soft: hsla_from_rgb_u8(59, 130, 246, 0.16),
            hover_bg: Hsla::white().opacity(0.08),
            danger: hsla_from_rgb_u8(239, 68, 68, 1.0),
            success: hsla_from_rgb_u8(16, 185, 129, 1.0),
            warning: hsla_from_rgb_u8(245, 158, 11, 1.0),
            radius_md: px(10.0),
            radius_lg: px(14.0),
        }
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;

    #[test]
    fn authored_canvas_color_does_not_change_the_selected_theme_tone() {
        let mut theme = ActiveThemeState::default();
        theme.tone = twilight_theme::ThemeTone::PureWhite;
        theme.palette.app_bg = hsla_from_rgb_u8(18, 52, 86, 1.);
        assert!(!resolve_workspace_palette(Some(&theme)).is_dark);
        theme.tone = twilight_theme::ThemeTone::Dark;
        theme.palette.app_bg = Hsla::white();
        assert!(resolve_workspace_palette(Some(&theme)).is_dark);
    }
}

pub(crate) fn workspace_card(_id: impl Into<ElementId>, pal: &WorkspacePalette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(pal.radius_lg)
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
}

pub(crate) fn section_heading(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    pal: &WorkspacePalette,
) -> Div {
    let sub: SharedString = subtitle.into();
    let mut col = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .child(title.into()),
        );
    if !sub.is_empty() {
        col = col.child(
            div()
                .text_size(px(12.0))
                .text_color(pal.fg_muted)
                .child(sub),
        );
    }
    col
}

pub(crate) fn badge_pill(label: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.into())
}

pub(crate) fn labeled_switch_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    pal: &WorkspacePalette,
) -> Div {
    switch_row_content(title, subtitle, pal, BohrSwitch::new(id, checked)
        .size(BohrSwitchSize::Md).disabled(disabled).on_toggle(on_toggle))
}

fn switch_row_content(title: impl Into<SharedString>, subtitle: impl Into<SharedString>,
    pal: &WorkspacePalette, switch: BohrSwitch) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .min_h(px(54.0))
        .py(px(10.0))
        .px(px(4.0))
        .border_b_1()
        .border_color(pal.card_border.opacity(0.55))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .child(subtitle.into()),
                ),
        )
        .child(switch)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn labeled_slider_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    suffix: impl Into<SharedString>,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    disabled: bool,
    on_change: impl Fn(f64, &mut Window, &mut App) + Clone + 'static,
    pal: &WorkspacePalette,
) -> Div {
    let base_id = id.into();
    let slider_id = ElementId::Name(SharedString::from(format!("{base_id}-slider")));
    let edit_id = ElementId::Name(SharedString::from(format!("{base_id}-val")));
    let cb_slider = on_change.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(title.into()),
                )
                .child(
                    EditableRangeValue::new(edit_id, value, min, max)
                        .step(step)
                        .suffix(suffix)
                        .disabled(disabled)
                        .on_change(on_change),
                ),
        )
        .child(
            BohrSlider::new(slider_id, value, min, max)
                .step(step)
                .disabled(disabled)
                .on_change(move |v, _, win, app| cb_slider(v, win, app)),
        )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn labeled_select_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    selected_id: impl Into<SharedString>,
    options: Vec<SelectOption>,
    open: bool,
    disabled: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_select: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    pal: &WorkspacePalette,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .min_h(px(54.0))
        .py(px(10.0))
        .px(px(4.0))
        .border_b_1()
        .border_color(pal.card_border.opacity(0.55))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .child(subtitle.into()),
                ),
        )
        .child(
            BohrSelect::new(id, selected_id, options)
                .open(open)
                .disabled(disabled)
                .w(px(200.0))
                .on_toggle(on_toggle)
                .on_select(on_select),
        )
}
