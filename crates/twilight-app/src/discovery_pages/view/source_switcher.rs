use super::{Pages, col, row};
use gpui::{
    Anchor, Bounds, BoxShadow, Context, Div, FocusHandle, Hsla, Pixels, Point, Role, SharedString,
    Size, Subscription, Window, anchored, deferred, point, prelude::*, px,
};
use std::{cell::Cell, rc::Rc};
use twilight_core::DiscoveryContext;
use twilight_core::twilight_plugins::types::TwilightMediaProviderRegistration as Provider;
use twilight_ui::{
    BohrPalette,
    controls::{CONTROL_HEIGHT_FIELD_PX, CONTROL_PAD_X_SM_PX},
    icons::prime_icon,
    theme_cx::parse_css_color,
};

/// A provider's display name; the bundled NetEase provider registers an English name.
pub(in crate::discovery_pages) fn provider_label(p: &Provider) -> String {
    if p.id == "ncm" { "网易云音乐".into() } else { p.name.clone() }
}

pub(in crate::discovery_pages) struct SourceSwitcher {
    pub(in crate::discovery_pages) open: bool,
    anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    group: FocusHandle,
    trigger: FocusHandle,
    blur: Option<Subscription>,
}

impl SourceSwitcher {
    pub(in crate::discovery_pages) fn new(cx: &mut Context<Pages>) -> Self {
        Self {
            open: false,
            anchor: Default::default(),
            group: cx.focus_handle(),
            trigger: cx.focus_handle().tab_stop(true),
            blur: None,
        }
    }

    pub(super) fn render(
        &mut self,
        scope: &DiscoveryContext,
        active: &Provider,
        palette: &BohrPalette,
        window: &mut Window,
        cx: &mut Context<Pages>,
    ) -> Div {
        let enabled = scope.options.len() > 1;
        let open = enabled && self.open;
        let neutral = palette.neutral_900;
        let hover = palette.subtle_bg;
        let accent = palette.primary;
        let accent_line = accent.opacity(0.34);
        let size = palette.font_size_body;
        let aria = if enabled {
            format!("切换音源，当前为{}", provider_label(active))
        } else {
            format!("当前音源：{}", provider_label(active))
        };
        let mut trigger = row()
            .id("disc-provider")
            .role(Role::Button)
            .aria_label(aria)
            .aria_disabled(!enabled)
            .h(px(38.))
            .max_w(px(220.))
            .px(px(12.))
            .gap(px(8.))
            .rounded_full()
            .border_1()
            .border_color(if open {
                accent_line
            } else {
                neutral.opacity(0.12)
            })
            .bg(if open {
                hover
            } else {
                palette.card_bg.opacity(0.86)
            })
            .shadow(shadow(
                neutral,
                if open { 0.12 } else { 0.08 },
                if open { 16. } else { 12. },
                if open { 36. } else { 32. },
            ))
            .text_size(size)
            .text_color(if enabled {
                palette.neutral_700
            } else {
                palette.neutral_500
            })
            .child(provider_icon(active, size * (15. / 14.), accent))
            .child(gpui::div().min_w_0().truncate().child(provider_label(active)));
        if enabled {
            trigger = trigger
                .track_focus(&self.trigger)
                .aria_expanded(open)
                .cursor_pointer()
                .hover(move |d| d.bg(hover).border_color(accent_line))
                .focus_visible(move |d| d.border_color(accent))
                .on_click(cx.listener(|s, _, w, cx| {
                    w.focus(&s.sources.trigger, cx);
                    s.sources.open = !s.sources.open;
                    cx.stop_propagation();
                    cx.notify()
                }));
            if self.blur.is_none() {
                self.blur = Some(cx.on_focus_out(&self.group, window, |s, _, _, cx| {
                    if s.sources.open {
                        s.sources.open = false;
                        cx.notify()
                    }
                }));
            }
        }
        let anchor = self.anchor.clone();
        let trigger_focus = self.trigger.clone();
        let trigger = gpui::div()
            .on_children_prepainted(move |bounds, w, cx| {
                let next = bounds.first().copied();
                record("disc-provider", bounds, w, cx);
                record_focus("disc-provider", &trigger_focus, w, cx);
                if anchor.replace(next) != next && open {
                    w.refresh();
                }
            })
            .child(trigger);
        let mut root = gpui::div()
            .id("disc-provider-switcher")
            .flex_shrink_0()
            .track_focus(&self.group)
            .child(trigger);
        if open && let Some(bounds) = self.anchor.get() {
            let (origin, width, max_height) = placement(bounds, window.viewport_size());
            let anchor = self.anchor.clone();
            let hover = palette.hover_bg;
            let mut menu = col()
                .id("disc-provider-menu")
                .role(Role::ListBox)
                .aria_label("选择音源")
                .w(width)
                .max_h(max_height)
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(px(14.))
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.card_border)
                .shadow(shadow(neutral, 0.18, 18., 42.))
                .occlude()
                .on_mouse_down_out(cx.listener(move |s, e: &gpui::MouseDownEvent, _, cx| {
                    if !anchor.get().is_some_and(|b| b.contains(&e.position)) {
                        s.sources.open = false;
                        cx.notify();
                    }
                }));
            let mut options = Vec::with_capacity(scope.options.len());
            for option in &scope.options {
                let selected = option.id == active.id;
                let provider = option.id.clone();
                let key = format!("disc-source-{provider}");
                let focus = window
                    .use_keyed_state(format!("{key}-focus"), cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone();
                options.push(focus.clone());
                let item = row()
                    .id(SharedString::from(key.clone()))
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .track_focus(&focus)
                    .flex_shrink_0()
                    .min_h(px(CONTROL_HEIGHT_FIELD_PX))
                    .px(px(CONTROL_PAD_X_SM_PX))
                    .gap(px(10.))
                    .rounded(palette.control_radius_sm)
                    .text_size(size)
                    .text_color(neutral)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(hover))
                    .hover(move |d| d.bg(hover))
                    .focus_visible(move |d| d.bg(hover).text_color(accent))
                    .child(provider_icon(option, size, accent))
                    .child(
                        gpui::div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(provider_label(option)),
                    )
                    .when(selected, |d| {
                        d.child(prime_icon("check", size * (12. / 14.), accent))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        w.focus(&s.sources.trigger, cx);
                        s.select(provider.clone(), cx);
                    }));
                menu = menu.child(
                    gpui::div()
                        .flex_shrink_0()
                        .on_children_prepainted(move |bounds, w, cx| {
                            record(&key, bounds, w, cx);
                            record_focus(&key, &focus, w, cx);
                        })
                        .child(item),
                );
            }
            root = root.on_key_down(cx.listener(move |s, event: &gpui::KeyDownEvent, w, cx| {
                if !s.sources.open {
                    return;
                }
                let modifiers = event.keystroke.modifiers;
                match event.keystroke.key.as_str() {
                    "escape" => {
                        s.sources.open = false;
                        w.focus(&s.sources.trigger, cx);
                    }
                    "tab" if !modifiers.control && !modifiers.platform && !modifiers.alt => {
                        // GPUI paints the deferred list after ordinary controls.
                        // Keep the browser's logical order: trigger, options,
                        // then the next ordinary control after the trigger.
                        let focused_option = options.iter().position(|option| option.is_focused(w));
                        match tab_target(focused_option, options.len(), modifiers.shift) {
                            TabTarget::Option(index) => w.focus(&options[index], cx),
                            TabTarget::Trigger => w.focus(&s.sources.trigger, cx),
                            TabTarget::Leave => {
                                s.sources.open = false;
                                w.focus(&s.sources.trigger, cx);
                                if modifiers.shift { w.focus_prev(cx); } else { w.focus_next(cx); }
                            }
                        }
                    }
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }));
            root = root.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(origin)
                        .child(mark("disc-provider-menu".into(), menu)),
                )
                .with_priority(12),
            );
        }
        gpui::div().max_w_full().flex_shrink_0().child(root)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TabTarget {
    Trigger,
    Option(usize),
    Leave,
}

fn tab_target(focused_option: Option<usize>, count: usize, reverse: bool) -> TabTarget {
    match (focused_option, reverse) {
        (Some(0), true) => TabTarget::Trigger,
        (Some(index), true) => TabTarget::Option(index - 1),
        (Some(index), false) if index + 1 < count => TabTarget::Option(index + 1),
        (None, false) if count > 0 => TabTarget::Option(0),
        _ => TabTarget::Leave,
    }
}

fn mark(key: String, element: impl IntoElement) -> Div {
    gpui::div()
        .on_children_prepainted(move |bounds, w, cx| record(&key, bounds, w, cx))
        .child(element)
}

fn record(key: &str, bounds: Vec<Bounds<Pixels>>, w: &Window, cx: &mut gpui::App) {
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let id = format!("window:{:?}:{key}", w.window_handle().window_id());
        twilight_ui::audit::record(id, bounds, cx);
    }
}

fn record_focus(key: &str, focus: &FocusHandle, w: &Window, cx: &mut gpui::App) {
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let focused = focus.is_focused(w);
        let value = serde_json::json!({
            "focus": focused, "focusVisible": focused && w.last_input_was_keyboard()
        });
        let id = format!(
            "window:{:?}:streaming-state-{key}",
            w.window_handle().window_id()
        );
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(id, value.to_string());
    }
}

fn provider_icon(provider: &Provider, size: Pixels, accent: Hsla) -> gpui::AnyElement {
    let ui = provider.ui.as_ref();
    let icon = ui
        .and_then(|ui| {
            ui.icon
                .split_whitespace()
                .find_map(|c| c.strip_prefix("pi-"))
        })
        .unwrap_or("music");
    let ink = ui
        .and_then(|ui| ui.color.as_deref())
        .and_then(parse_css_color)
        .unwrap_or(accent);
    prime_icon(icon, size, ink)
}

fn shadow(ink: Hsla, opacity: f32, dy: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: ink.opacity(opacity),
        offset: point(px(0.), px(dy)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

fn placement(anchor: Bounds<Pixels>, viewport: Size<Pixels>) -> (Point<Pixels>, Pixels, Pixels) {
    let room_below = (viewport.height - anchor.bottom() - px(16.)).max(px(0.));
    let room_above = (anchor.top() - px(16.)).max(px(0.));
    let up = room_below < px(200.) && room_above > room_below;
    let height = (if up { room_above } else { room_below }).min(px(320.));
    let width = px(220.).min((viewport.width - px(16.)).max(px(0.)));
    let x = (anchor.right() - width)
        .min(viewport.width - width - px(8.))
        .max(px(8.));
    let y = if up {
        (anchor.top() - height - px(8.)).max(px(8.))
    } else {
        anchor.bottom() + px(8.)
    };
    (point(x, y), width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn provider_tab_order_survives_deferred_paint_and_exits_at_both_ends() {
        assert_eq!(tab_target(None, 2, false), TabTarget::Option(0));
        assert_eq!(tab_target(Some(0), 2, false), TabTarget::Option(1));
        assert_eq!(tab_target(Some(1), 2, false), TabTarget::Leave);
        assert_eq!(tab_target(Some(1), 2, true), TabTarget::Option(0));
        assert_eq!(tab_target(Some(0), 2, true), TabTarget::Trigger);
        assert_eq!(tab_target(None, 2, true), TabTarget::Leave);
    }

    #[test]
    fn provider_menu_preserves_the_right_edge_when_room_allows() {
        let b = Bounds::new(point(px(950.), px(54.)), size(px(120.), px(38.)));
        assert_eq!(
            placement(b, size(px(1180.), px(727.))),
            (point(px(850.), px(100.)), px(220.), px(320.)),
        );
    }

    #[test]
    fn provider_menu_clamps_to_the_viewport_and_uses_room_above() {
        let b = Bounds::new(point(px(22.), px(450.)), size(px(120.), px(38.)));
        assert_eq!(
            placement(b, size(px(200.), px(540.))),
            (point(px(8.), px(122.)), px(184.), px(320.)),
        );
    }
}
