use super::*;
use gpui::{AnyElement, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use twilight_ui::{ActiveThemeState, BohrInput, BohrSelect, SelectOption};
pub(super) fn col() -> Div {
    div().flex().flex_col().min_w_0().gap(px(8.))
}
pub(super) fn row() -> Div {
    div().flex().flex_wrap().items_end().gap(px(8.))
}
pub(super) fn txt(v: &Value) -> String {
    v.as_str().unwrap_or("").to_owned()
}
pub(super) fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub(super) fn options(items: &[(&str, &str)]) -> Vec<SelectOption> {
    items
        .iter()
        .map(|(v, l)| SelectOption::new(*v, *l))
        .collect()
}
pub(super) fn mark(id: String, e: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .on_children_prepainted(move |b, _, c| twilight_ui::audit::record(id.clone(), b, c))
        .child(e)
}
impl Panel {
    pub(super) fn button(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: &'static str,
        args: Value,
        enabled: bool,
        primary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = id.into();
        let label = label.into();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let focus = w
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let key = args.clone();
        let b = div()
            .id(SharedString::from(id.clone()))
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .aria_disabled(!enabled)
            .text_size(px(13.))
            .line_height(px(19.5))
            .px(px(11.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(if primary { p.primary } else { p.card_border })
            .bg(if primary { p.primary } else { p.card_bg })
            .text_color(if primary { p.on_accent } else { p.primary })
            .child(label)
            .when(!enabled, |d| d.opacity(0.48))
            .when(enabled, |d| {
                d.track_focus(&focus)
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(move |s| s.border_color(p.primary))
                    .hover(move |s| s.bg(if primary { p.primary_hover } else { p.hover_bg }))
                    .on_click(cx.listener(move |p, _, _, cx| p.act(action, args.clone(), cx)))
                    .on_key_down(cx.listener(move |p, e: &gpui::KeyDownEvent, _, cx| {
                        if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            p.act(action, key.clone(), cx);
                            cx.stop_propagation();
                        }
                    }))
            });
        mark(id, b).into_any_element()
    }
    pub(super) fn input(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        value: String,
        action: &'static str,
        args: Value,
        multiline: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = id.into();
        let label = label.into();
        let weak = cx.entity().downgrade();
        let local = id.clone();
        let focus = w
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let mut input = BohrInput::new(SharedString::from(id.clone()), value)
            .w_full()
            .h(px(34.))
            .font_size(13.)
            .max_length(match action {
                "setName" | "setRenameName" => 80,
                "setSavedSearch" => 160,
                _ => {
                    if multiline {
                        8192
                    } else {
                        512
                    }
                }
            })
            .disabled(self.frame["editable"] != true)
            .track_focus(focus)
            .on_change(move |value, _, cx| {
                let _ = weak.update(cx, |p, cx| {
                    if action == "local" {
                        p.inputs.insert(local.clone(), value);
                        cx.notify();
                    } else {
                        let mut a = args.as_array().cloned().unwrap_or_default();
                        a.push(json!(value));
                        p.act(action, json!(a), cx);
                    }
                });
            });
        if multiline {
            input = input.multiline(2).h(px(62.));
        }
        col()
            .flex_1()
            .min_w(px(100.))
            .gap(px(4.))
            .text_size(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(mark(id, input))
    }
    pub(super) fn select(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        value: String,
        choices: Vec<SelectOption>,
        action: &'static str,
        args: Value,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = id.into();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let label = label.into();
        let weak = cx.entity().downgrade();
        let change = weak.clone();
        let outside = weak.clone();
        let key = id.clone();
        let local = id.clone();
        let select = BohrSelect::new(SharedString::from(id.clone()), value, choices)
            .w_full()
            .inline_metrics(34., 13.)
            .compact_surface(p.card_bg, p.fg, p.card_border)
            .open(self.menu == id)
            .disabled(!enabled)
            .on_menu_outside(move |_, _, cx| {
                let _ = outside.update(cx, |p, cx| {
                    p.menu.clear();
                    cx.notify();
                });
            })
            .on_toggle(move |open, _, cx| {
                let _ = weak.update(cx, |p, cx| {
                    p.menu = if open { key.clone() } else { String::new() };
                    cx.notify();
                });
            })
            .on_select(move |v, _, cx| {
                let _ = change.update(cx, |p, cx| {
                    if action == "addition" {
                        p.additions.insert(local.clone(), v.to_string());
                        p.menu.clear();
                        cx.notify();
                    } else {
                        let mut a = args.as_array().cloned().unwrap_or_default();
                        a.push(json!(v.as_ref()));
                        p.act(action, json!(a), cx);
                    }
                });
            });
        col()
            .flex_1()
            .min_w(px(100.))
            .gap(px(4.))
            .text_size(px(12.))
            .when(!label.is_empty(), |d| {
                d.child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            })
            .child(mark(id, select))
    }
    pub(super) fn hint(&self, text: impl Into<String>, cx: &Context<Self>) -> Div {
        div()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(cx.global::<ActiveThemeState>().palette.neutral_500)
            .child(text.into())
    }
    pub(super) fn pager(
        &self,
        id: &str,
        page: &Value,
        size: u64,
        action: &'static str,
        prefix: Vec<Value>,
        enabled: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let offset = page["offset"].as_u64().unwrap_or(0);
        let total = page["total"].as_u64().unwrap_or(0);
        let end = (offset + rows(&page["items"]).len() as u64).min(total);
        let mut prev = prefix.clone();
        prev.push(json!(offset.saturating_sub(size)));
        let mut next = prefix;
        next.push(json!(offset + size));
        row()
            .items_center()
            .child(self.button(
                format!("{id}-prev"),
                "上一页",
                action,
                json!(prev),
                enabled && offset > 0,
                false,
                w,
                cx,
            ))
            .child(self.hint(
                format!(
                    "{}–{end} / {total}",
                    if total == 0 { 0 } else { offset + 1 }
                ),
                cx,
            ))
            .child(self.button(
                format!("{id}-next"),
                "下一页",
                action,
                json!(next),
                enabled && end < total,
                false,
                w,
                cx,
            ))
    }
}
