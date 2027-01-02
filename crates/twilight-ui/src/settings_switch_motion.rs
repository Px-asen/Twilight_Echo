//! Mouse, keyboard and reduced-motion feedback for settings-page .toggle-switch.
use crate::{
    CubicBezier,
    control_clock::{Timing, Tween, policy},
};
use gpui::{prelude::*, *};
use std::{rc::Rc, time::Instant};

pub(crate) struct Paint {
    pub off: Hsla,
    pub on: Hsla,
    pub thumb: Hsla,
    pub shadow: BoxShadow,
    pub off_border: Option<Hsla>,
    pub focus: Hsla,
    pub focus_width: f32,
    pub focus_offset: f32,
    pub panel_ms: f32,
    pub hover_ms: f32,
    pub ease: CubicBezier,
}

struct State {
    focus: FocusHandle,
    hovered: bool,
    checked: bool,
    track: Tween<f32>,
    thumb: Tween<f32>,
    halo: Tween<f32>,
    hover: Tween<f32>,
    pop: Option<Instant>,
}

fn timing(ms: f32, curve: CubicBezier) -> Timing {
    Timing {
        duration: ms / 1000.,
        delay: 0.,
        curve,
    }
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_color(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let alpha = mix(a.a, b.a, t);
    let component = |x, y| {
        if alpha > 0. {
            mix(x * a.a, y * b.a, t) / alpha
        } else {
            0.
        }
    };
    Rgba {
        r: component(a.r, b.r),
        g: component(a.g, b.g),
        b: component(a.b, b.b),
        a: alpha,
    }
    .into()
}

pub(crate) fn render(
    id: ElementId,
    name: Option<SharedString>,
    checked: bool,
    disabled: bool,
    geometry: (f32, f32, f32, f32, f32),
    paint: Paint,
    toggle: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (width, height, inset, thumb, travel) = geometry;
    let audit_id = id.to_string();
    let now = Instant::now();
    let tier = policy(window, cx);
    let full = tier > 120;
    let target = if checked { 1. } else { 0. };
    let state = window.use_keyed_state(format!("settings-switch-state-{audit_id}"), cx, |_, cx| {
        State {
            focus: cx.focus_handle().tab_stop(true),
            hovered: false,
            checked,
            track: Tween::new(target, now),
            thumb: Tween::new(target, now),
            halo: Tween::new(target, now),
            hover: Tween::new(0., now),
            pop: if checked && full { Some(now) } else { None },
        }
    });
    let (focus, track_t, thumb_t, halo_t, hover_t, pop_scale, keyboard) =
        state.update(cx, |s, _| {
            let keyboard = s.focus.is_focused(window) && window.last_input_was_keyboard();
            if checked != s.checked {
                s.checked = checked;
                s.pop = (checked && full).then_some(now);
            }
            if !full {
                s.pop = None;
            }
            let sample = |clock: &mut Tween<f32>, to: f32, ms: f32| {
                clock.sample(to, timing(ms, paint.ease), now, mix)
            };
            let (track, a) = sample(
                &mut s.track,
                target,
                if full {
                    paint.panel_ms
                } else if tier > 0 {
                    120.
                } else {
                    0.
                },
            );
            let (knob, b) = sample(
                &mut s.thumb,
                target,
                if full && !keyboard {
                    paint.panel_ms
                } else {
                    0.
                },
            );
            let (halo, c) = sample(&mut s.halo, target, if full { paint.panel_ms } else { 0. });
            let (hover, d) = sample(
                &mut s.hover,
                if full && s.hovered && !disabled {
                    1.
                } else {
                    0.
                },
                if full { paint.hover_ms } else { 0. },
            );
            let mut pop = 1.;
            if let Some(start) = s.pop {
                let phase =
                    now.duration_since(start).as_secs_f32() * 1000. / paint.panel_ms.max(0.01);
                if phase >= 1. {
                    s.pop = None;
                } else if phase < 0.45 {
                    pop = mix(1., 1.16, paint.ease.sample(phase / 0.45));
                } else {
                    pop = mix(1.16, 1., paint.ease.sample((phase - 0.45) / 0.55));
                }
            }
            if a || b || c || d || s.pop.is_some() {
                window.request_animation_frame();
            }
            (s.focus.clone(), track, knob, halo, hover, pop, keyboard)
        });
    let scale = 1. + 0.05 * hover_t;
    let (w, h) = (width * scale, height * scale);
    let knob = thumb * scale * pop_scale;
    let stretch = if full && !keyboard && !disabled
        && crate::ActiveThemeState::for_window(window, cx)
            .is_some_and(crate::ActiveThemeState::floating_controls_glass)
    {
        4. * thumb_t * (1. - thumb_t)
    } else {
        0.
    };
    let knob_width = knob * (1. + 0.24 * stretch);
    let x = (inset + travel * thumb_t + thumb / 2.) * scale - knob_width / 2.;
    let y = (height * scale - knob) / 2.;
    let mut shadows = vec![];
    if halo_t > 0. {
        shadows.push(BoxShadow {
            color: paint.on.opacity(0.12 * halo_t),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(3. * halo_t * scale),
            inset: false,
        });
    }
    if let Some(border) = paint.off_border.filter(|_| track_t < 1.) {
        shadows.push(BoxShadow {
            color: border.opacity(border.a * (1. - track_t)),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(scale),
            inset: true,
        });
    }
    let hovered = state.clone();
    let mut hit = div()
        .id(id)
        .role(Role::Switch)
        .aria_disabled(disabled)
        .when_some(name, |button, value| button.aria_label(value))
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .absolute()
        .left(px((width - w) / 2.))
        .top(px((height - h) / 2.))
        .w(px(w))
        .h(px(h))
        .rounded_full()
        .bg(mix_color(paint.off, paint.on, track_t))
        .shadow(shadows)
        .on_hover(move |over, w, c| {
            hovered.update(c, |s, _| s.hovered = *over);
            w.refresh();
        });
    if disabled {
        hit = hit.opacity(0.45);
    } else if let Some(cb) = toggle {
        hit = hit
            .track_focus(&focus)
            .tab_stop(true)
            .cursor_pointer()
            .on_click(move |_, w, c| cb(!checked, w, c));
    }
    if keyboard && !disabled {
        let d = paint.focus_width + paint.focus_offset;
        hit = hit.child(
            div()
                .absolute()
                .left(px(-d))
                .top(px(-d))
                .w(px(w + 2. * d))
                .h(px(h + 2. * d))
                .rounded_full()
                .border(px(paint.focus_width))
                .border_color(paint.focus),
        );
    }
    // Keep the historical audit contract: the recorded bounds are the real thumb.
    if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
        let obs = audit_id.clone();
        cx.global_mut::<crate::audit::NativeUiAudit>().values.insert(format!("switch-pose-{obs}"),
            serde_json::json!({"on":checked,"width":w,"left":inset+travel*thumb_t,"knob":pop_scale,"halo":halo_t,"track":track_t,"tier":tier,"focus":keyboard}).to_string());
    }
    let knob_ink = div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(knob_width))
        .h(px(knob))
        .rounded_full()
        .bg(paint.thumb.opacity(1. - 0.34 * stretch))
        .when(stretch > 0., |d| d.border_1().border_color(gpui::white().opacity(0.75 * stretch)))
        .shadow(vec![paint.shadow])
        .child(
            canvas(
                move |bounds, _, cx| crate::audit::record(audit_id.clone(), vec![bounds], cx),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .child(hit.child(knob_ink))
        .into_any_element()
}
