use super::types::MusicMetadataCommand;
use crate::native_style_scope::ControlStyle;
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc, time::Instant};

struct Channel {
    from: f32,
    to: f32,
    previous: f32,
    ms: f32,
    time: Instant,
}
impl Channel {
    fn rest(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            previous: v,
            ms: 0.,
            time: Instant::now(),
        }
    }
    fn moving(&self) -> bool {
        self.time.elapsed().as_secs_f32() * 1000. < self.ms
    }
    fn value(&self) -> f32 {
        let t = if self.ms > 0. {
            (self.time.elapsed().as_secs_f32() * 1000. / self.ms).min(1.)
        } else {
            1.
        };
        self.from + (self.to - self.from) * crate::presence_motion::bezier(t, 0.22, 1., 0.36, 1.)
    }
    fn retarget(&mut self, to: f32, ms: f32) {
        if ms == 0. {
            self.ms = 0.;
        }
        if self.to == to {
            return;
        }
        let v = self.value();
        self.ms = if self.moving() && to == self.previous {
            ms * ((v - to) / (self.to - to)).abs()
        } else {
            ms
        };
        self.previous = self.to;
        self.from = v;
        self.to = to;
        self.time = Instant::now();
    }
}
struct Feedback {
    hover: Channel,
    opacity: Channel,
    pointer: bool,
    space: bool,
}
type Handler = Option<Rc<dyn Fn(MusicMetadataCommand, &mut Window, &mut App)>>;
/// MusicMetadataSettings.vue uses .soft-button only for the two capability actions.
#[derive(IntoElement)]
pub(super) struct MetadataSoftButton {
    pub id: &'static str,
    pub label: &'static str,
    pub command: MusicMetadataCommand,
    pub callback: Handler,
    pub disabled: bool,
    pub tier: u32,
}
impl RenderOnce for MetadataSoftButton {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let disabled = self.disabled;
        let (state, focus) = w
            .use_keyed_state(format!("metadata-pill-{id}"), cx, |_, cx| {
                (
                    Rc::new(RefCell::new(Feedback {
                        hover: Channel::rest(0.),
                        opacity: Channel::rest(if disabled { 0.5 } else { 1. }),
                        pointer: false,
                        space: false,
                    })),
                    cx.focus_handle().tab_stop(true),
                )
            })
            .read(cx)
            .clone();
        let theme = crate::ActiveThemeState::for_window(w, cx);
        let var = |k: &str| {
            theme
                .and_then(|t| t.runtime.css_variables.get(k))
                .map(String::as_str)
        };
        let color =
            |k: &str, default: Hsla| var(k).and_then(crate::parse_css_color).unwrap_or(default);
        let dark = theme.is_some_and(|t| t.palette.is_dark);
        let ink = color(
            "--te-settings-text",
            if dark { white() } else { rgb(0x1a1a1a).into() },
        );
        let base = color(
            "--te-settings-search-bg",
            if dark {
                rgba(0xffffff0f).into()
            } else {
                rgb(0xeef0f3).into()
            },
        )
        .to_rgb();
        let over = color(
            "--te-hover-bg",
            if dark {
                rgba(0xffffff14).into()
            } else {
                rgb(0xf3f4f6).into()
            },
        )
        .to_rgb();
        let ring = color(
            "--te-control-focus-color",
            theme
                .map(|t| t.palette.primary)
                .unwrap_or_else(|| rgb(0x2563eb).into()),
        );
        let length = |key: &str, default: f32| {
            var(key)
                .and_then(|s| s.trim().strip_suffix("px")?.parse::<f32>().ok())
                .unwrap_or(default)
        };
        let radius = px(length("--te-control-radius-pill", 999.));
        let pad = px(length("--te-control-pad-x-md", 14.));
        let height = px(length("--te-control-height-md", 34.));
        let ring_width = px(length("--te-control-focus-width", 2.));
        let ring_gap = px(length("--te-control-focus-offset", 2.));
        let time = var("--te-motion-hover")
            .and_then(|s| {
                s.trim()
                    .strip_suffix("ms")
                    .and_then(|v| v.parse::<f32>().ok())
                    .or_else(|| {
                        s.trim()
                            .strip_suffix('s')?
                            .parse::<f32>()
                            .ok()
                            .map(|v| 1000. * v)
                    })
            })
            .unwrap_or(160.);
        let ms = if self.tier == 0 || !w.is_visible() {
            0.
        } else if self.tier == 120 {
            120.
        } else {
            time
        };
        let (phase, alpha, moving) = {
            let mut s = state.borrow_mut();
            if ms == 0. {
                s.hover.ms = 0.;
            }
            if disabled {
                s.space = false;
                s.pointer = false;
            }
            let alpha = if disabled {
                0.5
            } else if s.pointer || s.space {
                0.8
            } else {
                1.
            };
            s.opacity.retarget(
                alpha,
                if self.tier == 120 && w.is_visible() {
                    120.
                } else {
                    0.
                },
            );
            (
                s.hover.value(),
                s.opacity.value(),
                s.hover.moving() || s.opacity.moving(),
            )
        };
        if moving {
            w.request_animation_frame();
        }
        let lerp = |a: f32, b: f32| a + (b - a) * phase;
        let a = lerp(base.a, over.a);
        let mix = |b: f32, h: f32| {
            if a > 0. {
                lerp(b * base.a, h * over.a) / a
            } else {
                0.
            }
        };
        let bg = Rgba {
            r: mix(base.r, over.r),
            g: mix(base.g, over.g),
            b: mix(base.b, over.b),
            a,
        };
        let has_focus = focus.is_focused(w);
        let keyboard = w.last_input_was_keyboard();
        let focused = has_focus && keyboard;
        let mut element = twilight_theme::native_style::Element::new("button", &["soft-button"]);
        element.state.disabled = disabled;
        element.state.focus = focus.is_focused(w);
        let css = ControlStyle::new(element, w, cx);
        let ch = css.clone();
        let ca = css.clone();
        let sh = state.clone();
        let pressed = state.clone();
        let up = state.clone();
        let outside = state.clone();
        let cmd = self.command;
        let cb: Handler = self.callback.map(|dispatch| {
            Rc::new(
                move |cmd: MusicMetadataCommand, w: &mut Window, cx: &mut App| {
                    if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                        cx.update_global::<crate::audit::NativeUiAudit, _>(|a, _| {
                            let count = a
                                .values
                                .entry(format!("{id}-activations"))
                                .or_insert_with(|| "0".into());
                            *count = (count.parse::<u64>().unwrap_or(0) + 1).to_string();
                        });
                    }
                    dispatch(cmd, w, cx);
                },
            ) as Rc<dyn Fn(MusicMetadataCommand, &mut Window, &mut App)>
        });
        let click = cb.clone();
        let run = cmd.clone();
        let key_state = state.clone();
        let key_cb = cb.clone();
        let key_cmd = cmd.clone();
        let down = focus.clone();
        let mut node=div().on_children_prepainted(move|bounds,_,cx|crate::audit::record(id.into(),bounds.into_iter().take(1).collect(),cx)).id(id).role(Role::Button).aria_label(self.label).aria_disabled(disabled)
            .relative().flex_none().min_h(height).px(pad).rounded(radius).flex().justify_center().items_center()
            .text_size(px(14.)).line_height(px(23.1)).font_weight(FontWeight::NORMAL).text_color(ink).bg(bg).opacity(alpha)
            .on_hover(move|over,w,_|{sh.borrow_mut().hover.retarget(if *over{1.}else{0.},ms);w.refresh();})
            .hover(move|s|ch.hover(s))
            .child(self.label)
            .child(canvas(move|b,w,cx|{crate::audit::record(format!("{id}-box"),vec![b],cx);
                if cx.try_global::<crate::audit::NativeUiAudit>().is_some(){cx.update_global::<crate::audit::NativeUiAudit,_>(|a,_|{a.values.insert(format!("{id}-state"),serde_json::json!({"frame":w.layout_pass(),"mix":phase,"opacity":alpha,"disabled":disabled,"hasFocus":has_focus,"keyboard":keyboard,"focusVisible":focused}).to_string());});}},|_,_,_,_|{}).absolute().inset_0());
        if disabled {
            node = node.cursor_not_allowed();
        } else {
            node = node
                .track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .active(move |s| ca.active(s))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    pressed.borrow_mut().pointer = true;
                    down.focus(w, cx);
                    w.refresh();
                })
                .on_mouse_up(MouseButton::Left, move |_, w, _| {
                    up.borrow_mut().pointer = false;
                    w.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
                    outside.borrow_mut().pointer = false;
                    w.refresh();
                })
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &click {
                        cb(run.clone(), w, cx)
                    }
                })
                .on_key_down(move |e, w, cx| {
                    match e.keystroke.key.as_str() {
                        "enter" => {
                            if let Some(cb) = &key_cb {
                                cb(key_cmd.clone(), w, cx)
                            }
                        }
                        "space" => {
                            key_state.borrow_mut().space = true;
                            w.refresh()
                        }
                        _ => return,
                    };
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_key_up(move |e, w, cx| {
                    if e.keystroke.key == "space" && std::mem::take(&mut state.borrow_mut().space) {
                        if let Some(cb) = &cb {
                            cb(cmd.clone(), w, cx)
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                        w.refresh();
                    }
                });
            if focused {
                let outset = ring_width + ring_gap;
                node = node.child(
                    div()
                        .absolute()
                        .top(-outset)
                        .left(-outset)
                        .right(-outset)
                        .bottom(-outset)
                        .rounded(radius)
                        .border(ring_width)
                        .border_color(ring),
                );
            }
        }
        css.apply(node)
    }
}
