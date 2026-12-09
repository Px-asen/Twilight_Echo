use gpui::{prelude::*, *};
use std::collections::HashMap;

/// Search results stay keyed by library file/provider + track identity; two providers
/// may return exactly the same public song ID.
#[derive(Clone, serde::Serialize)]
pub struct Health {
    pub id: String,
    pub name: String,
    pub label: String,
    pub detail: String,
    pub error: bool,
    pub warning: bool,
}
struct Hint(String);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<twilight_ui::ActiveThemeState>().palette;
        div()
            .max_w(px(360.))
            .px(px(9.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(p.card_bg)
            .text_color(p.fg)
            .border_1()
            .border_color(p.card_border)
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
#[derive(Default, Clone)]
pub struct Status {
    pub summary: String,
    pub health: Vec<Health>,
    pub labels: HashMap<String, String>,
    pub error: bool,
}
pub(super) fn panel(s: &Status, dark: bool, cx: &App) -> AnyElement {
    let p = &cx.global::<twilight_ui::ActiveThemeState>().palette;
    let chips = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(s.health.iter().map(|health| {
            let (name, detail, bad) = (&health.name, &health.label, health.error);
            let hover = health.detail.clone();
            let tint = if bad {
                rgb(if dark { 0xff8d9f } else { 0xbe123c })
            } else {
                rgb(if dark { 0x5ee2bd } else { 0x047857 })
            };
            div()
                .id(SharedString::from(format!("online-health-{}", health.id)))
                .aria_label(hover.clone())
                .tooltip(move |_, cx| cx.new(|_| Hint(hover.clone())).into())
                .rounded_full()
                .border_1()
                .border_color(Hsla::from(tint).opacity(0.25))
                .bg(Hsla::from(tint).opacity(0.1))
                .px(px(8.))
                .py(px(3.))
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(tint)
                .max_w(px(230.))
                .truncate()
                .child(format!("{name} · {detail}"))
        }));
    div()
        .mx(px(32.))
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("online-catalog-status".into(), b, cx)
        })
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(14.))
        .min_h(px(34.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.primary.opacity(0.18))
        .bg(if dark {
            rgba(0xd6d4dd32)
        } else {
            rgba(0xd1c8f02c)
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(twilight_ui::icons::prime_icon(
                    if s.error {
                        "exclamation-circle"
                    } else {
                        "search"
                    },
                    px(13.),
                    p.primary,
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.fg)
                        .child(s.summary.clone()),
                ),
        )
        .child(chips)
        .into_any_element()
}
