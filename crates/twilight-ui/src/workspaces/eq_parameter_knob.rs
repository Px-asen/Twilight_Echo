//! EqParameterKnob.vue: local gesture preview followed by one committed edit.
use super::*;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Parameter {
    Frequency,
    Gain,
    Q,
}
impl Parameter {
    fn limits(self) -> (f64, f64, f64) {
        match self {
            Self::Frequency => (10., 96000., 1.),
            Self::Gain => (-24., 24., 0.1),
            Self::Q => (0.1, 20., 0.01),
        }
    }
    pub(super) fn normalize(self, value: f64) -> f64 {
        let (lo, hi, step) = self.limits();
        ((value.clamp(lo, hi) / step).round() * step * 100.).round() / 100.
    }
    fn position(self, value: f64) -> f64 {
        let (lo, hi, _) = self.limits();
        let value = value.clamp(lo, hi);
        if self == Self::Gain {
            (value - lo) / (hi - lo)
        } else {
            (value / lo).ln() / (hi / lo).ln()
        }
    }
    fn at(self, ratio: f64) -> f64 {
        let (lo, hi, _) = self.limits();
        let t = ratio.clamp(0., 1.);
        self.normalize(if self == Self::Gain {
            lo + (hi - lo) * t
        } else {
            lo * (hi / lo).powf(t)
        })
    }
    pub(super) fn nudge(self, value: f64, direction: f64, fine: bool) -> f64 {
        self.normalize(if self == Self::Gain {
            value + direction * if fine { 0.1 } else { 0.5 }
        } else {
            value
                * (match self {
                    Self::Frequency => {
                        if fine {
                            1.005_f64
                        } else {
                            1.025_f64
                        }
                    }
                    _ => {
                        if fine {
                            1.01_f64
                        } else {
                            1.08_f64
                        }
                    }
                })
                .powf(direction)
        })
    }
    fn caption(self) -> &'static str {
        match self {
            Self::Frequency => "FREQ",
            Self::Gain => "GAIN",
            Self::Q => "Q",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Frequency => "频率",
            Self::Gain => "增益",
            Self::Q => "Q 值",
        }
    }
    fn text(self, v: f64) -> String {
        match self {
            Self::Frequency => format!("{v:.0}"),
            Self::Gain => format!("{v:.1}"),
            Self::Q => format!("{v:.2}"),
        }
    }
}
type Changed = Rc<dyn Fn(Option<f64>, &mut Window, &mut App)>;
type Commit = Rc<dyn Fn(f64, &mut Window, &mut App)>;
struct State {
    value: f64,
    confirmed: f64,
    dirty: bool,
    drag: Option<(f32, f64)>,
    wheel: Option<Instant>,
    focus: FocusHandle,
    preview: Changed,
    commit: Commit,
    _blur: Subscription,
}
impl State {
    fn preview(&mut self, value: f64, w: &mut Window, cx: &mut App) {
        if value != self.value {
            self.value = value;
            self.dirty = value != self.confirmed;
            (self.preview)(Some(value), w, cx);
            w.refresh();
        }
    }
    fn finish(&mut self, w: &mut Window, cx: &mut App) {
        self.drag = None;
        self.wheel = None;
        (self.preview)(None, w, cx);
        if self.dirty {
            self.dirty = false;
            self.confirmed = self.value;
            (self.commit)(self.value, w, cx);
        }
        w.refresh();
    }
}
#[derive(IntoElement)]
pub(super) struct Knob {
    pub id: String,
    pub parameter: Parameter,
    pub value: f64,
    pub disabled: bool,
    pub surface: Hsla,
    pub raised: Hsla,
    pub ink: Hsla,
    pub accent: Hsla,
    pub preview: Changed,
    pub commit: Commit,
}
impl RenderOnce for Knob {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.parameter;
        let now = Instant::now();
        let state = w.use_keyed_state(format!("{}-gesture", self.id), cx, |w, cx| {
            let focus = cx.focus_handle().tab_stop(true);
            let blur = cx.on_blur(&focus, w, |s: &mut State, w, cx| s.finish(w, cx));
            State {
                value: self.value,
                confirmed: self.value,
                dirty: false,
                drag: None,
                wheel: None,
                focus,
                preview: self.preview.clone(),
                commit: self.commit.clone(),
                _blur: blur,
            }
        });
        let (value, focus, dragging) = state.update(cx, |s, cx| {
            s.preview = self.preview;
            s.commit = self.commit;
            if (self.disabled && (s.drag.is_some() || s.wheel.is_some() || s.dirty))
                || s.wheel
                    .is_some_and(|last| now.duration_since(last) >= Duration::from_millis(140))
            {
                s.finish(w, cx);
            }
            if s.drag.is_none() && s.wheel.is_none() {
                s.value = self.value;
                s.confirmed = self.value;
            }
            if s.wheel.is_some() {
                w.request_animation_frame();
            }
            (s.value, s.focus.clone(), s.drag.is_some())
        });
        let id = self.id.clone();
        let move_state = state.clone();
        let down = state.clone();
        let up = state.clone();
        let out = state.clone();
        let wheel = state.clone();
        let keys = state.clone();
        let ink = self.ink;
        let accent = self.accent;
        let ratio = p.position(value) as f32;
        let disabled = self.disabled;
        let focus_visible = focus.is_focused(w) && w.last_input_was_keyboard();
        let face = div()
            .id(SharedString::from(format!("{}-face", self.id)))
            .role(Role::Slider)
            .aria_label(p.label())
            .aria_numeric_value(value)
            .aria_numeric_value_step(p.limits().2)
            .aria_disabled(disabled)
            .track_focus(&focus)
            .tab_stop(!disabled)
            .relative()
            .size(px(60.))
            .rounded_full()
            .when(!disabled, |d| d.cursor(CursorStyle::ResizeUpDown))
            .child(
                canvas(
                    move |b, _, cx| {
                        crate::audit::record(format!("{id}-face"), vec![b], cx);
                        b
                    },
                    move |b, _, w, _| {
                        let center = b.center();
                        if focus_visible {
                            let mut outline = PathBuilder::stroke(px(2.));
                            for i in 0..=96 {
                                let angle = i as f32 / 96. * std::f32::consts::TAU;
                                let point = center + point(px(35. * angle.cos()), px(35. * angle.sin()));
                                if i == 0 { outline.move_to(point); } else { outline.line_to(point); }
                            }
                            if let Ok(outline) = outline.build() { w.paint_path(outline, accent); }
                        }
                        let start = 135_f32.to_radians();
                        let radius = 26.25;
                        for (fraction, color) in [(1., ink.opacity(0.18)), (ratio, accent)] {
                            let mut path = PathBuilder::stroke(px(1.5));
                            for i in 0..=64 {
                                let a = start + i as f32 / 64. * 270_f32.to_radians() * fraction;
                                let v = center + point(px(radius * a.cos()), px(radius * a.sin()));
                                if i == 0 {
                                    path.move_to(v)
                                } else {
                                    path.line_to(v)
                                }
                            }
                            if let Ok(path) = path.build() {
                                w.paint_path(path, color);
                            }
                        }
                        let drag = move_state.clone();
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                            if phase != DispatchPhase::Bubble || !e.dragging() {
                                return;
                            }
                            drag.update(cx, |s, cx| {
                                if let Some((last, position)) = s.drag {
                                    let position = (position
                                        + (last - e.position.y.as_f32()) as f64 / 180.
                                            * if e.modifiers.shift { 0.1 } else { 1. })
                                    .clamp(0., 1.);
                                    s.drag = Some((e.position.y.as_f32(), position));
                                    s.preview(p.at(position), w, cx);
                                    cx.stop_propagation();
                                }
                            });
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .inset(px(8.))
                    .rounded_full()
                    .bg(self.raised)
                    .border_1()
                    .border_color(if dragging { accent } else { ink.opacity(0.18) })
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, w, _| {
                                let a = 135_f32.to_radians() + ratio * 270_f32.to_radians();
                                let mut path = PathBuilder::stroke(px(2.));
                                let center = b.center();
                                path.move_to(center + point(px(12. * a.cos()), px(12. * a.sin())));
                                path.line_to(center + point(px(17. * a.cos()), px(17. * a.sin())));
                                if let Ok(path) = path.build() {
                                    w.paint_path(path, ink.opacity(0.74));
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
            .when(!disabled, |d| {
                d.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    down.update(cx, |s, cx| {
                        s.finish(w, cx);
                        s.focus.focus(w, cx);
                        s.drag = Some((e.position.y.as_f32(), p.position(s.value)));
                    });
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    up.update(cx, |s, cx| s.finish(w, cx))
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                    out.update(cx, |s, cx| {
                        if s.drag.is_some() {
                            s.finish(w, cx)
                        }
                    })
                })
                .on_scroll_wheel(move |e, w, cx| {
                    let delta = e.delta.pixel_delta(px(16.)).y.as_f32();
                    if delta == 0. {
                        return;
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    wheel.update(cx, |s, cx| {
                        if s.drag.is_none() {
                            let value = p.nudge(
                                s.value,
                                if delta > 0. { 1. } else { -1. },
                                e.modifiers.shift,
                            );
                            if value != s.value {
                                s.preview(value, w, cx);
                                s.wheel = Some(Instant::now());
                            }
                        }
                    });
                })
                .on_key_down(move |e, w, cx| {
                    let direction = match e.keystroke.key.as_str() {
                        "up" | "right" => 1.,
                        "down" | "left" => -1.,
                        _ => 0.,
                    };
                    if direction == 0. && !matches!(e.keystroke.key.as_str(), "home" | "end") {
                        return;
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    keys.update(cx, |s, cx| {
                        s.finish(w, cx);
                        let value = if direction != 0. {
                            p.nudge(s.value, direction, e.keystroke.modifiers.shift)
                        } else if e.keystroke.key == "home" {
                            p.limits().0
                        } else {
                            p.limits().1
                        };
                        s.preview(value, w, cx);
                        s.finish(w, cx);
                    });
                })
            });
        let text = p.text(value);
        let input_id = format!("{}-value", self.id);
        let editor = w.use_keyed_state(format!("{input_id}-editor"), cx, |w, cx| {
            crate::settings_text_input::SettingsTextInput::new(
                input_id.clone(),
                text.clone(),
                w,
                cx,
            )
        });
        editor.update(cx, |e, _| {
            let state = state.clone();
            e.configure_range(
                &text,
                p.limits(),
                disabled,
                Some(Rc::new(move |text, w, cx| {
                    if let Ok(v) = text.parse::<f64>() {
                        state.update(cx, |s, cx| {
                            s.finish(w, cx);
                            s.preview(p.normalize(v), w, cx);
                            s.finish(w, cx);
                        });
                    }
                })),
            );
            e.set_inline_font_size(11.);
            e.set_inline_ink(Some((ink, ink.opacity(0.74))));
        });
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            let a = cx.global_mut::<crate::audit::NativeUiAudit>();
            a.text_inputs.insert(input_id.clone(), editor.downgrade());
            a.values
                .insert(format!("{}-value", self.id), value.to_string());
        }
        let input_focus = editor.read(cx).focus_handle().is_focused(w);
        let input_audit = input_id.clone();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.))
            .when(disabled, |d| d.opacity(0.35))
            .child(face)
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink.opacity(0.74))
                    .child(p.caption()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .min_h(px(22.))
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(input_audit.clone(), b, cx)
                            })
                            .id(SharedString::from(input_id))
                            .w(px(if p == Parameter::Q { 48. } else { 50. }))
                            .h(px(22.))
                            .px(px(4.))
                            .rounded(px(3.))
                            .bg(self.surface)
                            .border_1()
                            .border_color(if input_focus {
                                accent
                            } else {
                                ink.opacity(0.10)
                            })
                            .child(editor),
                    )
                    .when(p != Parameter::Q, |d| {
                        d.child(
                            div()
                                .text_size(px(10.))
                                .text_color(ink.opacity(0.74))
                                .child(if p == Parameter::Gain { "dB" } else { "Hz" }),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Parameter::*;
    #[test]
    fn source_parameter_ranges_and_precision() {
        assert_eq!(Frequency.at(0.), 10.);
        assert_eq!(Frequency.at(1.), 96000.);
        assert_eq!(Gain.at(1.), 24.);
        assert_eq!(Q.at(1.), 20.);
        assert_eq!(Frequency.nudge(1000., 1., false), 1025.);
        assert_eq!(Frequency.nudge(1000., -1., true), 995.);
        assert_eq!(Gain.nudge(0., 1., true), 0.1);
        assert_eq!(Q.nudge(1., 1., false), 1.08);
        assert_eq!(Q.nudge(1., 1., true), 1.01);
    }
}
