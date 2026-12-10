use super::SettingsPageView;
use super::types::SettingsSectionKey;
use super::super::{WorkspacePalette, switch_row_content};
use crate::icons::prime_icon;
use gpui::{AnyElement, Hsla, IntoElement, ParentElement, Pixels, Rgba, Styled, div};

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
            "unloadHiddenMainWindow" => "unload-hidden-main-window",
            "hardwareAcceleration" => "hardware-acceleration",
            _ => key,
        };
        self.target(
            target,
            switch_row_content(
                title.to_string(),
                sub.to_string(),
                pal,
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
