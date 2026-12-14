//! The original angle controls use the full stage edges, not controls over the record.
//! A component only owns input over its ruler; the empty stage remains pannable.
use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    Yaw,
    Pitch,
    Zoom,
}
impl Axis {
    fn id(self) -> &'static str {
        match self {
            Self::Yaw => "appearance-camera-yaw",
            Self::Pitch => "appearance-camera-pitch",
            Self::Zoom => "appearance-camera-zoom",
        }
    }
    fn label(self, locale: twilight_ui::UiLocale) -> &'static str {
        match self {
            Self::Yaw => twilight_ui::l(locale, "左右视角", "Camera yaw"),
            Self::Pitch => twilight_ui::l(locale, "上下视角", "Camera pitch"),
            Self::Zoom => twilight_ui::l(locale, "相机缩放", "Camera zoom"),
        }
    }
    fn spec(self) -> (f64, f64, f64) {
        match self {
            Self::Yaw => (-60., 60., 1.),
            Self::Pitch => (-30., 30., 1.),
            Self::Zoom => (0.35, 4., 0.01),
        }
    }
    fn value(self, p: AppearanceCameraPose) -> f64 {
        match self {
            Self::Yaw => p.yaw_deg,
            Self::Pitch => p.pitch_deg,
            Self::Zoom => p.zoom,
        }
    }
    fn update(self, mut p: AppearanceCameraPose, v: f64) -> AppearanceCameraPose {
        let (min, max, step) = self.spec();
        let v = ((v / step).round() * step).clamp(min, max);
        match self {
            Self::Yaw => p.yaw_deg = v,
            Self::Pitch => p.pitch_deg = v,
            Self::Zoom => p.zoom = v,
        };
        p
    }
}
fn degree(n: f64) -> String {
    format!(
        "{}{}°",
        if n < 0. { "−" } else { "" },
        n.abs().round() as u32
    )
}
fn rail(
    axis: Axis,
    pose: AppearanceCameraPose,
    stage: &Entity<NativePreview>,
    cb: Option<Rc<dyn Fn(AppearanceCameraPose, &mut Window, &mut App)>>,
    fg: Hsla,
    bg: Hsla,
    cx: &mut App,
) -> AnyElement {
    let id = axis.id();
    let (min, max, step) = axis.spec();
    let focus = stage.read(cx).ruler_focus[match axis {
        Axis::Yaw => 0,
        Axis::Pitch => 1,
        Axis::Zoom => 2,
    }]
    .clone();
    let down = stage.clone();
    let key = cb.clone();
    let df = focus.clone();
    div()
        .id(id)
        .relative()
        .size_full()
        .cursor_pointer()
        .role(gpui::Role::Slider)
        .aria_label(axis.label(twilight_ui::ActiveLocaleState::current(cx)))
        .aria_value(if axis == Axis::Zoom {
            format!("{}%", (pose.zoom * 100.).round())
        } else {
            degree(axis.value(pose))
        })
        .tab_index(0)
        .tab_stop(true)
        .track_focus(&focus)
        .on_key_down(move |e, w, cx| {
            let value = axis.value(pose);
            let next = match e.keystroke.key.as_str() {
                "left" | "down" => value - step,
                "right" | "up" => value + step,
                "home" => min,
                "end" => max,
                "pageup" => value + step * 10.,
                "pagedown" => value - step * 10.,
                _ => return,
            };
            if let Some(cb) = &key {
                cb(axis.update(pose, next), w, cx)
            }
            cx.stop_propagation();
        })
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            canvas(
                move |b, w, cx| {
                    twilight_ui::audit::record(id.into(), vec![b], cx);
                    w.insert_hitbox(b, HitboxBehavior::Normal)
                },
                move |b, hit, w, _cx| {
                    let (width, height) = (b.size.width.as_f32(), b.size.height.as_f32());
                    let point_at = |q: f32, c: f32| {
                        let t = 0.024 + q * 0.952;
                        match axis {
                            Axis::Yaw => point(b.origin.x + px(t * width), b.origin.y + px(c)),
                            Axis::Pitch => point(b.origin.x + px(c), b.origin.y + px(t * height)),
                            Axis::Zoom => point(b.origin.x + px(t * width), b.origin.y + px(c)),
                        }
                    };
                    let curve = |q: f32| {
                        if axis == Axis::Zoom {
                            height * 0.5
                        } else {
                            42. - 84. * q + 84. * q * q
                        }
                    };
                    let mut stroke = PathBuilder::stroke(px(1.));
                    for i in 0..=64 {
                        let q = i as f32 / 64.;
                        let p = point_at(q, curve(q));
                        if i == 0 {
                            stroke.move_to(p)
                        } else {
                            stroke.line_to(p)
                        }
                    }
                    if let Ok(path) = stroke.build() {
                        w.paint_path(path, fg.opacity(0.65));
                    }
                    let mut ticks = PathBuilder::stroke(px(1.));
                    for i in 0..=12 {
                        let q = i as f32 / 12.;
                        let half = if i % 3 == 0 { 4. } else { 2. };
                        ticks.move_to(point_at(q, curve(q) - half));
                        ticks.line_to(point_at(q, curve(q) + half));
                    }
                    if let Ok(path) = ticks.build() {
                        w.paint_path(path, fg.opacity(0.75));
                    }
                    let mut q = ((axis.value(pose) - min) / (max - min)) as f32;
                    if axis == Axis::Pitch {
                        q = 1. - q;
                    }
                    let center = point_at(q, curve(q));
                    let circle = |r: f32| {
                        Bounds::new(
                            point(center.x - px(r), center.y - px(r)),
                            size(px(r * 2.), px(r * 2.)),
                        )
                    };
                    w.paint_quad(quad(
                        circle(5.5),
                        px(5.5),
                        bg,
                        px(0.),
                        bg,
                        BorderStyle::Solid,
                    ));
                    w.paint_quad(quad(
                        circle(3.5),
                        px(3.5),
                        fg,
                        px(0.),
                        fg,
                        BorderStyle::Solid,
                    ));
                    let write = move |position: Point<Pixels>, w: &mut Window, cx: &mut App| {
                        let f = match axis {
                            Axis::Pitch => {
                                1. - ((position.y - b.origin.y).as_f32() / height - 0.024) / 0.952
                            }
                            _ => ((position.x - b.origin.x).as_f32() / width - 0.024) / 0.952,
                        };
                        if let Some(cb) = &cb {
                            cb(
                                axis.update(pose, min + f64::from(f.clamp(0., 1.)) * (max - min)),
                                w,
                                cx,
                            )
                        }
                    };
                    let enter = down.clone();
                    let move_state = down.clone();
                    let exit = down.clone();
                    let begin = write.clone();
                    w.on_mouse_event(move |ev: &MouseDownEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble
                            && ev.button == MouseButton::Left
                            && hit.is_hovered(w)
                        {
                            enter.update(cx, |s, _| s.ruler_drag = Some(axis));
                            w.focus(&df, cx);
                            w.capture_pointer(hit.id);
                            begin(ev.position, w, cx);
                            cx.stop_propagation();
                        }
                    });
                    w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble
                            && move_state.read(cx).ruler_drag == Some(axis)
                            && ev.pressed_button == Some(MouseButton::Left)
                        {
                            write(ev.position, w, cx);
                            cx.stop_propagation();
                        }
                    });
                    w.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble
                            && ev.button == MouseButton::Left
                            && exit.read(cx).ruler_drag == Some(axis)
                        {
                            exit.update(cx, |s, _| s.ruler_drag = None);
                            w.release_pointer();
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}
pub(super) fn controls(
    p: AppearanceCameraPose,
    state: &Entity<NativePreview>,
    actions: &AppearanceWorkspaceActions,
    palette: &twilight_ui::theme_cx::BohrPalette,
    width: f32,
    height: f32,
    cx: &mut App,
) -> Vec<AnyElement> {
    use twilight_ui::l;
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let fg = palette.fg;
    let bg = palette.card_bg;
    let cb = actions.on_update_camera.clone();
    let strip = width.min(360.);
    let pitch_h = (height - 116.).max(64.);
    let read = |s: String| {
        div()
            .text_size(px(12.))
            .line_height(px(17.))
            .text_color(fg)
            .child(s)
    };
    let yaw = div()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(56.))
        .h(px(56.))
        .child(rail(Axis::Yaw, p, state, cb.clone(), fg, bg, cx));
    let yaw_read = div()
        .absolute()
        .left(px(width * 0.5 - 45.))
        .w(px(90.))
        .bottom(px(44.))
        .flex()
        .justify_center()
        .child(read(format!("{}  {}", l(locale, "左右", "Yaw"), degree(p.yaw_deg))));
    let pitch = div()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .h(px(pitch_h))
        .w(px(56.))
        .child(rail(Axis::Pitch, p, state, cb.clone(), fg, bg, cx));
    let pitch_read = div()
        .absolute()
        .left(px(52.))
        .top(px(pitch_h * 0.5 - 18.))
        .w(px(34.))
        .flex()
        .flex_col()
        .items_center()
        .child(read(l(locale, "上下", "Pitch").into()))
        .child(read(degree(p.pitch_deg)));
    let restore = cb.clone();
    let activate = cb.clone();
    let ret_focus = state.read(cx).ruler_focus[3].clone();
    let controls = div()
        .absolute()
        .left(px((width - strip) * 0.5))
        .bottom_0()
        .w(px(strip))
        .h(px(32.))
        .px(px(8.))
        .rounded(px(16.))
        .bg(bg.opacity(0.72))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(read(l(locale, "缩放", "Zoom").into()))
        .child(
            div()
                .flex_1()
                .h(px(32.))
                .child(rail(Axis::Zoom, p, state, cb, fg, bg, cx)),
        )
        .child(
            div()
                .w(px(42.))
                .flex()
                .justify_end()
                .child(read(format!("{}%", (p.zoom * 100.).round() as u32))),
        )
        .child(
            div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("appearance-camera-return-2d".into(), b, cx)
                })
                .id("appearance-camera-return-2d")
                .track_focus(&ret_focus)
                .tab_index(0)
                .tab_stop(true)
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        if let Some(cb) = &activate {
                            cb(
                                AppearanceCameraPose {
                                    exploded_3d: false,
                                    ..p
                                },
                                w,
                                cx,
                            )
                        }
                        cx.stop_propagation()
                    }
                })
                .h(px(32.))
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(l(locale, "返回2D", "Back to 2D"))
                .child(read(l(locale, "返回2D", "Back to 2D").into()))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    if let Some(cb) = &restore {
                        cb(
                            AppearanceCameraPose {
                                exploded_3d: false,
                                ..p
                            },
                            w,
                            cx,
                        )
                    }
                    cx.stop_propagation();
                }),
        );
    vec![
        yaw.into_any_element(),
        yaw_read.into_any_element(),
        pitch.into_any_element(),
        pitch_read.into_any_element(),
        controls.into_any_element(),
    ]
}
