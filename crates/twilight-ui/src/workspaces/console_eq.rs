//! The experience console mounts EqualizerPage in standalone mode, not the
//! compact EQ controls used inside the application's audio workbench.
use super::*;
use gpui::prelude::*;

impl AudioWorkspaceView {
    pub(super) fn console_graphic_frame(
        &self,
        body: gpui::Div,
        window: &Window,
        cx: &App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let global = crate::ActiveThemeState::try_global(cx).map(|s| &s.palette);
        let narrow = window.viewport_size().width <= px(620.);
        let mut rail = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(240.))
            .pt(px(90.))
            .px(px(20.))
            .pb(px(32.))
            .gap(px(12.))
            .bg(global.map_or(pal.card_bg, |p| p.card_bg))
            .border_r_1()
            .border_color(pal.card_border)
            .when(narrow, |d| d.w_full().flex_row().p(px(12.)));
        for (id, title, detail, icon, mode) in [
            (
                "graphic",
                crate::l(locale, "图形均衡器", "Graphic EQ"),
                crate::l(locale, "曲线、Master 与 10 波段塑形", "Curve, Master & 10-band shaping"),
                "chart-bar",
                EqMode::Graphic,
            ),
            (
                "parametric",
                crate::l(locale, "参数均衡器", "Parametric EQ"),
                crate::l(locale, "频率、滤波器、增益与 Q 值", "Frequency, filter, gain & Q"),
                "sliders-h",
                EqMode::Parametric,
            ),
        ] {
            let cb = self.actions.on_set_eq_mode.clone();
            let selected = self.model.eq_mode == mode;
            rail = rail.child(
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        crate::audit::record(format!("rhine-eq-nav-{id}"), b, cx)
                    })
                    .id(format!("rhine-eq-nav-{id}"))
                    .role(gpui::Role::Button)
                    .aria_label(title)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .py(px(14.))
                    .px(px(16.))
                    .rounded(px(16.))
                    .text_color(if selected { pal.primary } else { pal.fg_muted })
                    .when(selected, |d| {
                        d.border_1()
                            .border_color(pal.card_border)
                            .bg(global.map_or(pal.primary_soft, |p| p.primary.opacity(0.10)))
                    })
                    .hover(|s| s.bg(pal.hover_bg))
                    .focus_visible(|s| s.border_1().border_color(pal.primary))
                    .on_click(move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(mode, w, cx)
                        }
                    })
                    .child(crate::icons::prime_icon(
                        icon,
                        px(20.),
                        if selected { pal.primary } else { pal.fg_muted },
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(div().text_size(px(11.)).child(detail)),
                    ),
            );
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .when(narrow, |d| d.flex_col())
            .bg(global.map_or(pal.card_bg, |p| p.card_bg))
            .child(rail)
            .child(
                div()
                    .id("rhine-eq-content")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(40.))
                    .pr(px(50.))
                    .when(narrow, |d| d.p(px(16.)).pt(px(20.)))
                    .child(body),
            )
    }

    pub(super) fn console_graphic_header(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let toggle = self.actions.on_toggle_eq.clone();
        div()
            .w_full()
            .flex()
            .justify_between()
            .items_center()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(28.))
                            .line_height(px(36.))
                            .font_weight(FontWeight::BOLD)
                            .child(crate::l(locale, "图形均衡器", "Graphic EQ")),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "调整此面板会改变最终输出。",
                                "Adjusting this panel alters the final output.",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded_full()
                    .bg(pal.primary_soft)
                    .border_1()
                    .border_color(pal.card_border)
                    .px(px(16.))
                    .py(px(8.))
                    .child(if self.model.eq_enabled {
                        crate::l(locale, "已启用", "Enabled")
                    } else {
                        crate::l(locale, "已关闭", "Disabled")
                    })
                    .child(
                        BohrSwitch::new("rhine-graphic-eq-enabled", self.model.eq_enabled)
                            .size(BohrSwitchSize::Md)
                            .subtle_off(true)
                            .on_toggle(move |value, w, cx| {
                                if let Some(cb) = &toggle {
                                    cb(value, w, cx)
                                }
                            }),
                    ),
            )
    }
}
