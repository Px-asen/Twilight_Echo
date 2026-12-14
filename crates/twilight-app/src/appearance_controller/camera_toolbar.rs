use super::*;
use gpui::{prelude::*, *};
#[derive(IntoElement)]
pub(super) struct Toolbar(pub(super) SharedEventQueue);
impl RenderOnce for Toolbar {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use twilight_ui::l;
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let pal = theme.palette.clone();
        let events = self.0.clone();
        let key_events = self.0.clone();
        let focus = w.use_keyed_state("appearance-full-window-focus", cx, |w, cx| {
            let f = cx.focus_handle();
            w.focus(&f, cx);
            f
        });
        let f = focus.read(cx).clone();
        let button = |id: &'static str, label: &'static str, operation: u8| {
            let q = events.clone();
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .id(id)
                .h(px(44.))
                .px(px(13.))
                .rounded(px(10.))
                .border_1()
                .border_color(pal.card_border)
                .bg(if operation == 2 {
                    pal.primary
                } else {
                    pal.card_bg
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(if operation == 2 {
                    pal.on_accent
                } else {
                    pal.fg
                })
                .focusable().tab_stop(true).role(gpui::Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .child(label)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    push_event(
                        &q,
                        AppEvent::AppearanceDomainEvent(Event::ToggleFullPreview(false)),
                    );
                    match operation {
                        1 => push_event(&q, AppEvent::BarDiscard),
                        2 => push_event(&q, AppEvent::AppearanceSave),
                        _ => {}
                    }
                })
        };
        div()
            .absolute()
            .top(px(8.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("appearance-full-window-tools")
                    .track_focus(&f)
                    .on_key_down(move |e, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            push_event(
                                &key_events,
                                AppEvent::AppearanceDomainEvent(Event::ToggleFullPreview(false)),
                            )
                        }
                    })
                    .rounded(px(13.))
                    .p(px(10.))
                    .border_1()
                    .border_color(pal.card_border)
                    .bg(pal.card_bg)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(pal.fg)
                            .text_size(px(13.))
                            .child(l(locale, "外观预览 · 尚未保存", "Appearance preview · Unsaved")),
                    )
                    .child(button("appearance-full-return", l(locale, "返回编辑", "Back to editor"), 0))
                    .child(button("appearance-full-cancel", l(locale, "取消", "Cancel"), 1))
                    .child(button("appearance-full-save", l(locale, "保存并使用", "Save and apply"), 2)),
            )
    }
}
