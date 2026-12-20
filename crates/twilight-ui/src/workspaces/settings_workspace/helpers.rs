use super::SettingsPageView;
use super::types::SettingsSectionKey;
use super::super::WorkspacePalette;
use crate::icons::prime_icon;
use gpui::prelude::FluentBuilder as _;
use gpui::StyledImage as _;
use gpui::{AnyElement, Div, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Rgba, Styled, div, px};

pub(super) const CARD_INSET: f32 = 24.;
pub(super) const ROW_INSET: f32 = 16.;

pub(super) fn group_heading(title: &str, ink: impl Into<Hsla>) -> Div {
    div()
        .px(px(ROW_INSET))
        .text_size(px(14.))
        .line_height(px(21.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink.into())
        .child(title.to_owned())
}

pub(super) fn row_copy(title: &str, sub: &str, ink: impl Into<Hsla>, muted: impl Into<Hsla>) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(21.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink.into())
                .child(title.to_owned()),
        )
        .when(!sub.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(19.8))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(muted.into())
                    .child(sub.to_owned()),
            )
        })
}

pub(super) fn settings_row(copy: Div, control: impl IntoElement) -> Div {
    div()
        .w_full()
        .px(px(ROW_INSET))
        .py(px(14.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(24.))
        .child(copy)
        .child(div().flex_shrink_0().child(control))
}

pub(super) struct SectionColors {
    pub dark: bool,
    pub border_c: Rgba,
    pub card_bg: Rgba,
    pub inner_bg: Rgba,
    pub ink: Rgba,
    pub muted: Rgba,
}

impl SettingsPageView {
    pub(super) fn tier(&self)->u32{match self.model.appearance.motion_preference.as_str(){"off"=>0,"reduced"=>120,"system" if self.model.system_reduced_motion=>120,_=>280}}
    pub(super) fn disclosure(&self,key:&'static str,body:Option<AnyElement>)->AnyElement{crate::presence_motion::DisclosureSlot{key,body,tier:self.tier(),scope:self.disclosure_flow.clone()}.into_any_element()}
    pub(super) fn present(&self,key:&'static str,body:impl IntoElement)->AnyElement{self.disclosure(key,Some(body.into_any_element()))}
    pub(super) fn target(&self, id: &'static str, content: impl IntoElement) -> gpui::Div {
        let row = div().w_full().child(self.disclosure_flow.wrap(id,content));
        match &self.anchors {
            Some(anchors) => anchors.wrap(id, row),
            None => row,
        }
    }

    pub(super) fn bool_toggle(
        &self,
        pal: &WorkspacePalette,
        key: &'static str,
        title: &str,
        sub: &str,
        checked: bool,
    ) -> gpui::Div {
        let on_t = self.actions.on_toggle_bool.clone();
        let target = match key {
            "autoAnalyzeBpm" => "bpm-analysis",
            "metadataNewImports" => "metadata-new-imports",
            "metadataHistory" => "metadata-history",
            "metadataNcmFallback" => "metadata-ncm-fallback",
            "metadataAcoustid" => "metadata-acoustid",
            "metadataFanart" => "metadata-fanart",
            "unloadHiddenMainWindow" => "unload-hidden-main-window",
            "hardwareAcceleration" => "hardware-acceleration",
            _ => key,
        };
        self.target(
            target,
            settings_row(
                row_copy(title, sub, pal.fg, pal.fg_muted),
                crate::controls::BohrSwitch::new(format!("{}-b-{key}", self.id), checked)
                    .settings_style()
                    .accessible_name(title.to_string())
                    .on_toggle(move |v, w, a| {
                        if let Some(cb) = &on_t {
                            cb(key, v, w, a);
                        }
                    }),
            ),
        )
    }
}

pub(super) fn navigation_icon(
    key: SettingsSectionKey, size: Pixels, color: Hsla, window: &gpui::Window, cx: &gpui::App,
) -> AnyElement {
    if let Some(image) = crate::ActiveThemeState::for_window(window, cx)
        .and_then(|theme| theme.settings_navigation_image(key))
    {
        return gpui::img(image)
            .size(px(28.))
            .flex_shrink_0()
            .object_fit(gpui::ObjectFit::Contain)
            .with_fallback(move || settings_section_icon(key, size, color))
            .into_any_element();
    }
    settings_section_icon(key, size, color)
}

pub(super) fn settings_section_icon(key: SettingsSectionKey, size: Pixels, color: Hsla) -> AnyElement {
    prime_icon(
        match key {
            SettingsSectionKey::Overview => "th-large",
            SettingsSectionKey::General => "sliders-h",
            SettingsSectionKey::Appearance => "palette",
            SettingsSectionKey::Interface => "window-maximize",
            SettingsSectionKey::Lyrics => "align-left",
            SettingsSectionKey::Playback => "volume-up",
            SettingsSectionKey::Library => "folder-open",
            SettingsSectionKey::Storage => "download",
            SettingsSectionKey::Connections => "link",
            SettingsSectionKey::Hotkeys => "bolt",
            SettingsSectionKey::System => "cog",
            SettingsSectionKey::Updates => "info-circle",
        },
        size,
        color,
    )
}
