//! The search document owns both floating controls, including the slot reserved for a playing row.
use super::*;
use gpui::{Bounds, ScrollHandle};
use std::{cell::RefCell, rc::Rc, time::Instant};
type Row = Rc<RefCell<Option<(String, Bounds<Pixels>)>>>;
pub(super) fn playing_row(w: &mut Window, cx: &mut App) -> Row {
    w.use_keyed_state("search-document-playing-row", cx, |_, _| Row::default())
        .read(cx)
        .clone()
}
fn go(scroll: ScrollHandle, to: f32, smooth: bool, w: &mut Window, cx: &mut App) {
    let from = scroll.offset().y.as_f32();
    let duration = (from - to).abs().sqrt() * 0.02;
    let trace = cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .map(|_| Rc::new(RefCell::new(vec![(0f32, from)])));
    fn frame(
        scroll: ScrollHandle,
        to: f32,
        from: f32,
        last: f32,
        start: Instant,
        duration: f32,
        trace: Option<Rc<RefCell<Vec<(f32, f32)>>>>,
        w: &mut Window,
    ) {
        w.on_next_frame(move |w, cx| {
            let mut off = scroll.offset();
            if (last - off.y.as_f32()).abs() > 1. {
                return;
            }
            let elapsed = start.elapsed().as_secs_f32();
            let t = (elapsed / duration).clamp(0., 1.);
            let y = from
                + (to - from)
                    * twilight_ui::CubicBezier {
                        x1: 0.4,
                        y1: 0.,
                        x2: 0.,
                        y2: 1.,
                    }
                    .sample(t);
            if let Some(trace) = &trace {
                trace.borrow_mut().push((elapsed * 1000., y));
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                    .values
                    .insert(
                        "search-document-return-motion".into(),
                        serde_json::json!({"durationMs":duration*1000.,"samples":&*trace.borrow()})
                            .to_string(),
                    );
            }

            off.y = px(y);
            scroll.set_offset(off);
            w.refresh();
            if t < 1. {
                frame(scroll, to, from, y, start, duration, trace, w);
            }
        })
    }
    if smooth && (from - to).abs() >= 1. {
        frame(scroll, to, from, from, Instant::now(), duration, trace, w)
    } else {
        let mut off = scroll.offset();
        off.y = px(to);
        scroll.set_offset(off);
        w.refresh();
    }
}
pub(super) fn wrap(
    mut host: Div,
    scroll: ScrollHandle,
    player: Option<crate::metrics::ShellRect>,
    model: &StreamingPageModel,
    dark: bool,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let viewport = scroll.bounds();
    let max = scroll.max_offset().y.as_f32();
    let offset = -scroll.offset().y.as_f32();
    let bottom = player
        .filter(|p| p.x < viewport.right().as_f32() && p.right() > viewport.left().as_f32())
        .map_or(viewport.bottom(), |p| viewport.bottom().min(px(p.y)));
    let row = playing_row(w, cx);
    let target = row
        .borrow()
        .as_ref()
        .filter(|(id, _)| {
            model.current_playing_track_id.as_ref() == Some(id)
                && model.search_tracks.iter().any(|r| r.id == *id)
        })
        .and_then(|(_, b)| {
            (b.bottom() <= viewport.top() || b.top() >= bottom).then(|| {
                (offset + b.center().y.as_f32() - (viewport.top() + bottom).as_f32() / 2.)
                    .clamp(0., max)
            })
        });
    let show_top = max >= 8.
        && viewport.size.height >= px(320.)
        && offset >= (viewport.size.height.as_f32() * 0.5).clamp(240., 420.)
        && bottom - viewport.top() >= px(128.);
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let smooth = crate::control_transition::animation_enabled(w, cx);
    let (bg, hover, line, ink, shadow) = if dark {
        (
            0x1c1c1fe6,
            0x2e2e33f5,
            0xffffff24,
            0x60a5fa,
            "0 10px 28px rgba(0,0,0,.44)",
        )
    } else {
        (
            0xffffffeb,
            0xffffffff,
            0x0f172a1a,
            0x2563eb,
            "0 8px 24px rgba(15,23,42,.14)",
        )
    };
    for (id, label, glyph, target, gap) in [
        (
            "search-document-top",
            twilight_ui::l(locale, "回到开头", "Back to Top"),
            "\u{e08e}",
            show_top.then_some(0.),
            72.,
        ),
        (
            "search-document-locate",
            twilight_ui::l(locale, "定位正在播放的歌曲", "Locate Playing Track"),
            "\u{e1d6}",
            target,
            16.,
        ),
    ] {
        let now = Instant::now();
        let state = w.use_keyed_state(format!("{id}-presence"), cx, |_, _| {
            (
                crate::control_transition::Tween::new(0f32, now),
                crate::control_transition::Tween::new(0f32, now),
            )
        });
        let t = if target.is_some() { 1. } else { 0. };
        let lerp = |a: f32, b: f32, p: f32| a + (b - a) * p;
        let (alpha, transform, moving) = state.update(cx, |v, _| {
            let (alpha, a) = v.0.sample(
                t,
                crate::control_transition::Timing {
                    duration: if smooth { 0.16 } else { 0. },
                    ..Default::default()
                },
                now,
                lerp,
            );
            let (tf, b) = v.1.sample(
                t,
                crate::control_transition::Timing {
                    duration: if smooth { 0.28 } else { 0. },
                    curve: twilight_ui::parse_css_easing("cubic-bezier(0.16,1,0.3,1)"),
                    ..Default::default()
                },
                now,
                lerp,
            );
            (alpha, tf, a || b)
        });
        if moving {
            w.request_animation_frame();
        }
        if target.is_none() && alpha <= 0. {
            continue;
        }
        let scale = 0.92 + transform * 0.08;
        let handle = scroll.clone();
        let button = div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .when(target.is_some(), |button| {
                button.focusable().tab_stop(true).occlude().cursor_pointer()
            })
            .size(px(40. * scale))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(bg))
            .border_1()
            .border_color(rgba(line))
            .hover(move |d| d.bg(rgba(hover)))
            .focus_visible(move |d| d.border_color(rgb(ink)))
            .shadow(twilight_ui::parse_css_shadows(shadow))
            .when_some(target, |button, to| {
                button.on_click(move |_, w, cx| {
                    go(handle.clone(), -to, smooth, w, cx);
                    cx.stop_propagation();
                })
            })
            .child(
                div()
                    .font_family("Phosphor")
                    .text_size(px(18.))
                    .line_height(px(18.))
                    .text_color(rgb(ink))
                    .child(glyph),
            );
        host = host.child(
            div()
                .absolute()
                .right(px(26. + 20. * (1. - scale)))
                .bottom(viewport.bottom() - bottom + px(gap + 20. * (1. - scale)))
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .child(twilight_ui::css_motion::translated_target(
                    button,
                    point(px(0.), px(8. * (1. - transform))),
                    alpha,
                )),
        );
    }
    host
}
