//! Dashboard shelf links retain their layout while hover and press transform the painting.
use super::*;
use crate::local_pages::home_shelves_css as css;
use std::{cell::Cell, rc::Rc};
struct Motion {
    focus: FocusHandle,
    hovered: bool,
    pressed: bool,
    from: [f32; 3],
    target: [f32; 3],
    started: Instant,
}
pub(in crate::local_pages) fn render(
    id: &'static str,
    label: &'static str,
    body: f32,
    paper: Hsla,
    line: Hsla,
    ink: Hsla,
    accent: Hsla,
    animate: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let state = w.use_keyed_state(format!("{id}-motion"), cx, |_, cx| Motion {
        focus: cx.focus_handle().tab_stop(true),
        hovered: false,
        pressed: false,
        from: [0., 0., 1.],
        target: [0., 0., 1.],
        started: Instant::now(),
    });
    let focus = state.read(cx).focus.clone();
    let keyboard = focus.is_focused(w) && w.last_input_was_keyboard();
    let pointer = !w.last_input_was_keyboard() && !w.last_input_was_touch();
    let (v, moving) = state.update(cx, |s, _| {
        let hover = s.hovered && pointer;
        let pressed = s.pressed && !keyboard;
        let target = [
            if hover { 1. } else { 0. },
            if animate && hover && !pressed && !keyboard {
                2.
            } else {
                0.
            },
            if animate && pressed { 0.97 } else { 1. },
        ];
        if !animate || keyboard {
            s.from = target;
            s.target = target;
            return (target, false);
        }
        let t = (s.started.elapsed().as_secs_f32() / 0.16).min(1.);
        let p = twilight_ui::theme_cx::CubicBezier {
            x1: 0.22,
            y1: 1.,
            x2: 0.36,
            y2: 1.,
        }
        .sample(t);
        let value = std::array::from_fn(|i| s.from[i] + (s.target[i] - s.from[i]) * p);
        let changed = target != s.target;
        if changed {
            s.from = value;
            s.target = target;
            s.started = Instant::now();
        }
        (value, changed || (t < 1. && s.from != s.target))
    });
    if moving {
        w.request_animation_frame();
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(
                id.into(),
                serde_json::json!({"shift":v[1],"scale":v[2],"focus":keyboard}).to_string(),
            );
    }

    let pose = Rc::new(Cell::new(css::Pose {
        scale: v[2],
        x: v[1],
        y: 0.,
    }));
    let resolved_pose = pose.clone();
    let hovered = state.read(cx).hovered && pointer;
    let pressed = state.read(cx).pressed;
    let outline = focus.clone();
    let css_focus = focus.clone();
    let over = state.clone();
    let down = state.clone();
    let up = state.clone();
    let outside = state;
    let content = div()
        .relative()
        .flex_none()
        .min_h(px(38.))
        .px(px(14.))
        .border_1()
        .border_color(blend_color(line, ink.opacity(0.26), v[0]))
        .rounded_full()
        .bg(paper)
        .text_color(ink)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .font_weight(FontWeight::NORMAL)
        .text_size(px(14. * body))
        .line_height(px(23.1 * body))
        .child(
            TrackedText::new(format!("{id}-text"), label)
                .css_tracking()
                .fractional_line_height(),
        )
        .child(css::text(
            div()
                .font_family("Phosphor")
                .text_size(px(12. * body))
                .child("\u{e06c}"),
            "i",
            &["ph", "ph-arrow-right"],
        ))
        .child(
            canvas(
                move |bounds, _, cx| {
                    twilight_ui::audit::record(id.into(), vec![bounds], cx);
                    bounds
                },
                move |_, bounds, w, _| {
                    if outline.is_focused(w) && w.last_input_was_keyboard() {
                        w.paint_quad(quad(
                            bounds.dilate(px(6.)),
                            bounds.size.height / 2. + px(6.),
                            gpui::transparent_black(),
                            px(2.),
                            accent,
                            Default::default(),
                        ));
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .track_focus(&focus)
        .tab_stop(true)
        .cursor_pointer()
        .on_hover(move |v, w, cx| {
            over.update(cx, |s, _| s.hovered = *v);
            w.refresh();
        })
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            down.update(cx, |s, _| s.pressed = true);
            w.refresh();
        })
        .on_mouse_up(MouseButton::Left, move |_, w, cx| {
            up.update(cx, |s, _| s.pressed = false);
            w.refresh();
        })
        .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
            outside.update(cx, |s, _| s.pressed = false);
            w.refresh();
        })
        .on_click(click);
    let mut node = css::semantic("button", &["block-more"]);
    node.state.hover = hovered;
    node.state.active = pressed;
    let content = twilight_ui::native_style_scope::scope(content, node)
        .prepare(move |d, node, w, _| {
            node.state.focus = css_focus.is_focused(w);
            node.state.focus_visible = node.state.focus && w.last_input_was_keyboard();
            d
        })
        .resolve_style(move |d, style, w, _| {
            if let Some(style) = style {
                if let Some(transform) = style
                    .authored_property("transform")
                    .and_then(|v| css::transform(v, style.font_px, w))
                {
                    resolved_pose.set(transform);
                }
            }
            css::extra(d, style, w)
        })
        .into_any_element();
    css::Painted {
        child: content,
        pose,
    }
    .into_any_element()
}
