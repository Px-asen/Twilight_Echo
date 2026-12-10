use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::SettingsPageView;
use super::helpers::SectionColors;
use gpui::{App, InteractiveElement as _, ParentElement, SharedString, Styled, Window, div, px, rgb};

impl SettingsPageView {
    pub(super) fn render_interface(
        &self,
        mut pane: gpui::Div,
        _pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        _cx: &mut App,
    ) -> gpui::Div {
        let dark = sc.dark;
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let border_c =
            gpui::Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let control_shadow = vec![gpui::BoxShadow {
            color: gpui::Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let mut card = div()
            .id(SharedString::from(format!("{}-iface-card", self.id)))
            .w_full()
            .p(px(24.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow)
            .flex()
            .flex_col()
            .gap(px(24.0))
            .css_scope("section", &["glass-card","preview-section"]).css_id("interface");

        if let Some(editor) = &self.bar_editor {
            card = card.child(self.target("player-bar", editor.clone()));
        }
        if self.bar_editor.is_some() && self.mini_editor.is_some() {
            card = card.child(div().h(px(1.0)).w_full().bg(border_c));
        }
        if let Some(editor) = &self.mini_editor {
            card = card.child(self.target("mini-player", editor.clone()));
        }

        pane = pane.child(card);
        pane
    }
}
