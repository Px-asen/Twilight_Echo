//! Standard PlayerSeekProgress: track, waveform and loop are independent paint layers.
use super::{
    HifiToolsBridge, ShellAction, ShellActions, ShellInteractionState, format_mm_ss,
    played_waveform_bars, seek_pointer_ratio,
};
use gpui::{prelude::*, *};
use std::time::Instant;
use twilight_ui::{
    CubicBezier,
    control_clock::{Timing, Tween, policy},
};

pub(super) fn next_range_value(value: f64, maximum: f64, step: f64, key: &str) -> Option<f64> {
    if !maximum.is_finite() || maximum <= 0. || !value.is_finite() {
        return None;
    }
    // Both inputs use decimal steps (0.1s and 0.0005 of the duration). Like
    // HTML range, tie to the higher legal tick; binary division rounds 36.65/0.1 down.
    let ticks_per_unit = step.recip();
    let to_ticks = |units: f64| {
        let n = units * ticks_per_unit;
        n + 2. * f64::EPSILON * n.abs().max(1.)
    };
    let max_tick = to_ticks(maximum).floor();
    let tick = to_ticks(value).round().clamp(0., max_tick);
    let page = to_ticks(maximum / 10.).round().max(1.);
    let target = match key {
        "right" | "up" => tick + 1.,
        "left" | "down" => tick - 1.,
        "pageup" => tick + page,
        "pagedown" => tick - page,
        "home" => 0.,
        "end" => max_tick,
        _ => return None,
    }
    .clamp(0., max_tick);
    (target != tick).then_some(target / ticks_per_unit)
}
/// The fill chases small clock updates. The bars, time labels and input still expose the raw position.
#[derive(IntoElement)]
pub(super) struct ProgressFill {
    pub key: String,
    pub ratio: f32,
    pub immediate: bool,
    pub rounded: bool,
    pub background: Background,
    pub standard: bool,
}
impl RenderOnce for ProgressFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let target = f64::from(self.ratio) * 100.;
        let animate = policy(window, cx) > 120 && window.is_visible() && window.is_window_active() && !self.immediate;
        let state = window.use_keyed_state(self.key, cx, |_, _| {
            (
                twilight_ui::overlays::SmoothedValue::for_progress(target),
                now,
                false,
            )
        });
        let value = state.update(cx, |(clock, last, running), _| {
            if !animate || (target - clock.value()).abs() >= 2.5 {
                clock.snap_to(target);
                *running = false;
            } else {
                clock.set_target(target, true);
                let dt = if *running {
                    now.duration_since(*last).as_secs_f64() * 1000.
                } else {
                    0.
                };
                *running = clock.step(dt, true);
                if *running {
                    window.request_animation_frame();
                }
            }
            *last = now;
            clock.value() / 100.
        });
        let ratio = value as f32;
        let mut fill = div().relative().size_full();
        if self.rounded {
            fill = fill.child(twilight_ui::controls::rounded_progress_fill(ratio, self.background));
        } else {
            fill = fill.child(div().h_full().w(relative(ratio)).bg(self.background));
        }
        if self.standard {
            fill = fill.child(
                div().absolute().left_0().top_0().h_full().w(relative(ratio))
                    .child(marker("pb-standard-track-fill")),
            );
        }
        fill
    }
}

struct Motion {
    focus: FocusHandle,
    _blur: Subscription,
    hover: bool,
    keyboard: bool,
    rail: Tween<f32>,
    loop_rail: Tween<f32>,
    bars: Vec<Tween<f32>>,
}
fn marker(id: &'static str) -> impl IntoElement {
    canvas(
        move |b, _, cx| twilight_ui::audit::record(id.into(), vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
fn centered(height: f32, container: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px((container - height) * 0.5))
        .h(px(height))
}
/// Magnify the two halves of the rail at their boundary. The parent already
/// refracts the artwork; this needs no second backdrop capture during a drag.
pub(crate) fn drag_lens(vertical: bool, fill: Hsla, track: Hsla) -> Div {
    let (width, height) = if vertical { (18., 20.) } else { (22., 14.) };
    div().absolute().w(px(width)).h(px(height)).rounded_full().overflow_hidden()
        .shadow_sm().border_1().border_color(white().opacity(0.84))
        .bg(white().opacity(0.28))
        .child(div().absolute().rounded_full().overflow_hidden().bg(track)
            .when(vertical, |d| d.top_0().bottom_0().left(px(3.)).right(px(3.)))
            .when(!vertical, |d| d.left_0().right_0().top(px(2.)).bottom(px(2.)))
            .child(div().absolute().left_0().bottom_0().bg(fill)
                .when(vertical, |d| d.w_full().h(relative(0.5)))
                .when(!vertical, |d| d.h_full().w(relative(0.5)))))
        .child(div().absolute().top(px(1.)).left(px(4.)).right(px(4.)).h(px(1.)).bg(white().opacity(0.68)))
}

#[derive(IntoElement)]
pub(super) struct StandardSeek {
    pub locale: twilight_core::AppLocale,
    pub live: bool,
    pub duration: f64,
    pub value: f64,
    pub ratio: f32,
    pub hit_height: f32,
    pub full_width: bool,
    pub track: Hsla,
    pub fill: Background,
    pub wave_ink: Hsla,
    pub peaks: Vec<f32>,
    pub actions: ShellActions,
    pub interaction: ShellInteractionState,
}
impl RenderOnce for StandardSeek {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let enabled = !self.live && self.duration.is_finite() && self.duration > 0.;
        let now = Instant::now();
        let full = policy(w, cx) > 120;
        let owner = self.interaction.progress_owner.lock().unwrap().clone();
        let cancel = self.interaction.clone();
        let cancel_owner = owner.clone();
        let state = w.use_keyed_state(
            format!("standard-seek-motion-{owner:?}"),
            cx,
            |window, cx| {
                let focus = cx.focus_handle().tab_stop(true);
                let _blur = cx.on_blur(&focus, window, move |state: &mut Motion, w, _| {
                    state.keyboard = false;
                    if *cancel.progress_owner.lock().unwrap() == cancel_owner {
                        super::cancel_seek_drag(&cancel);
                    }
                    w.refresh();
                });
                Motion {
                    focus,
                    _blur,
                    hover: false,
                    keyboard: false,
                    rail: Tween::new(0., now),
                    loop_rail: Tween::new(0., now),
                    bars: Vec::new(),
                }
            },
        );
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx);
        let glass = theme.is_some_and(twilight_ui::ActiveThemeState::floating_controls_glass);
        let accent = theme.and_then(|t| t.tokens.color_opt("--accent-color"));
        let focus_ink = accent
            .or_else(|| theme.map(|t| t.palette.primary))
            .unwrap_or_else(|| rgb(0x2563eb).into());
        let loop_ink = accent.unwrap_or_else(|| rgb(0xf59e0b).into()).opacity(0.55);
        let loop_range = cx.try_global::<HifiToolsBridge>().and_then(|b| {
            let (a, z) = (b.ab_loop.a?, b.ab_loop.b?);
            (enabled && a.is_finite() && z.is_finite()).then(|| {
                let a = (a / self.duration).clamp(0., 1.);
                let end = (z / self.duration).clamp(a, 1.);
                (a as f32, (end - a) as f32)
            })
        });
        let dragging = self.interaction.progress_preview.lock().unwrap().is_some();
        let ratio = self.ratio;
        let count = self.peaks.len();
        let played_bars = played_waveform_bars(count, ratio);
        let played = |i: usize| {
            if i < played_bars {
                0.82
            } else {
                0.24
            }
        };
        let (h, lh, alphas, focus, keyboard) = state.update(cx, |m, _| {
            if !m.focus.is_focused(w) {
                m.keyboard = false;
            } else if w.last_input_was_keyboard() {
                m.keyboard = true;
            }
            let keyboard = enabled && m.focus.is_focused(w) && m.keyboard;
            let active = enabled && (m.hover || dragging);
            let height_timing = Timing {
                duration: if full { 0.12 } else { 0. },
                delay: 0.,
                curve: CubicBezier {
                    x1: 0.,
                    y1: 0.,
                    x2: 0.58,
                    y2: 1.,
                },
            };
            let alpha_timing = Timing {
                curve: CubicBezier {
                    x1: 0.25,
                    y1: 0.1,
                    x2: 0.25,
                    y2: 1.,
                },
                ..height_timing
            };
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let (track, moving) = m.rail.sample(
                if active || keyboard { 1. } else { 0. },
                height_timing,
                now,
                mix,
            );
            let (ab, loop_moving) =
                m.loop_rail
                    .sample(if active { 1. } else { 0. }, height_timing, now, mix);
            let mut running = moving || loop_moving;
            m.bars.truncate(count);
            while m.bars.len() < count {
                m.bars.push(Tween::new(played(m.bars.len()), now));
            }
            let alphas = m
                .bars
                .iter_mut()
                .enumerate()
                .map(|(i, b)| {
                    let (a, live) = b.sample(played(i), alpha_timing, now, mix);
                    running |= live;
                    a
                })
                .collect::<Vec<_>>();
            if running {
                w.request_animation_frame();
            }
            (
                3. + 4. * track,
                3. + 4. * ab,
                alphas,
                m.focus.clone(),
                keyboard,
            )
        });
        let hit = self.hit_height;
        let mut root = div()
            .id("pb-standard-seek")
            .role(Role::Slider)
            .relative()
            .h(px(hit))
            .min_w_0()
            .aria_label(match self.locale {
                twilight_core::AppLocale::EnUs => "Playback progress",
                _ => "播放进度",
            })
            .aria_disabled(!enabled)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(if self.duration.is_finite() {
                self.duration.max(0.)
            } else {
                0.
            })
            .aria_numeric_value(if enabled {
                self.value.clamp(0., self.duration)
            } else {
                0.
            })
            .aria_value(if self.live {
                "LIVE".into()
            } else {
                format!(
                    "{} / {}",
                    format_mm_ss(self.value),
                    format_mm_ss(self.duration)
                )
            })
            .when(self.full_width, |d| d.w_full().flex_shrink_0())
            .when(!self.full_width, |d| d.flex_1());
        if enabled {
            let hover = state.clone();
            let down = state.clone();
            let key = state.clone();
            let focus_down = focus.clone();
            let interaction = self.interaction.clone();
            let key_interaction = self.interaction.clone();
            let actions = self.actions.clone();
            let value = self.value;
            let max = self.duration;
            root = root
                .track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .on_hover(move |v, w, c| {
                    hover.update(c, |m, _| m.hover = *v);
                    w.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |ev, w, c| {
                    focus_down.focus(w, c);
                    down.update(c, |m, _| m.keyboard = false);
                    if let Some(bounds) = *interaction.progress_track_bounds.lock().unwrap() {
                        *interaction.progress_dragging.lock().unwrap() = true;
                        *interaction.progress_preview.lock().unwrap() =
                            Some(crate::view_model::ProgressPreview {
                                ratio: seek_pointer_ratio(bounds, ev.position.x.as_f32()),
                                bounds,
                            });
                    }
                    w.refresh();
                    c.stop_propagation();
                })
                .on_key_down(move |e, w, c| {
                    if e.keystroke.key == "tab"
                        && !super::should_ignore_seek_keystroke(&e.keystroke.modifiers)
                    {
                        super::cancel_seek_drag(&key_interaction);
                    }
                    key.update(c, |m, _| m.keyboard = true);
                    w.refresh();
                    if super::should_ignore_seek_keystroke(&e.keystroke.modifiers) {
                        return;
                    }
                    if let Some(next) = next_range_value(value, max, 0.1, &e.keystroke.key) {
                        actions.dispatch(&ShellAction::SeekRatio((next / max) as f32));
                    }
                    if matches!(
                        e.keystroke.key.as_str(),
                        "right" | "up" | "left" | "down" | "pageup" | "pagedown" | "home" | "end"
                    ) {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                });
        }
        if keyboard {
            root = root.child(
                div()
                    .absolute()
                    .left(px(-5.))
                    .right(px(-5.))
                    .top(px((hit - h) / 2. - 5.))
                    .h(px(h + 10.))
                    .rounded_full()
                    .border(px(2.))
                    .border_color(focus_ink),
            );
        }
        root = root.child(
            centered(h, hit)
                .right_0()
                .rounded_full()
                .overflow_hidden()
                .bg(self.track)
                .child(ProgressFill {
                    key: format!("standard-fill-{owner:?}"),
                    ratio,
                    immediate: dragging,
                    rounded: true,
                    background: self.fill,
                    standard: true,
                })
                .child(marker("pb-standard-track-visual")),
        );
        if count > 0 {
            let mut bars = div()
                .absolute()
                .inset_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(1.));
            for (amp, opacity) in self.peaks.into_iter().zip(alphas.iter().copied()) {
                let height = (hit
                    * if amp.is_finite() {
                        amp.clamp(0.12, 1.)
                    } else {
                        0.12
                    })
                .clamp(2., 18.);
                let mut ink = self.wave_ink;
                ink.a = opacity;
                bars = bars.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(height))
                        .rounded(px(1.))
                        .bg(ink),
                );
            }
            root = root.child(bars);
        }
        if let Some((start, span)) = loop_range {
            root = root.child(
                centered(lh, hit)
                    .left(relative(start))
                    .w(relative(span))
                    .rounded_full()
                    .bg(loop_ink)
                    .child(marker("pb-standard-loop")),
            );
        }
        if enabled && dragging && glass {
            root = root.child(div().absolute().left(relative(ratio)).top(px(hit / 2.))
                .child(drag_lens(false, self.wave_ink, self.track).left(px(-11.)).top(px(-7.))));
        }
        let bounds = self.interaction.progress_track_bounds.clone();
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("standard-seek-pose".into(),
                serde_json::json!({"height":h,"loopHeight":lh,"alpha":alphas,"ratio":ratio,"keyboard":keyboard,"dragging":dragging,"enabled":enabled}).to_string());
        }
        root.child(
            canvas(
                move |b, _, c| {
                    *bounds.lock().unwrap() = Some(b);
                    twilight_ui::audit::record("pb-standard-seek".into(), vec![b], c);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::next_range_value as target;
    #[test]
    fn chromium_range_pages_align_to_legal_ticks_and_do_not_commit_at_the_boundary() {
        for (initial, maximum, expected) in [
            (36.65, 183.14, 55.0),
            (30.0, 186.6, 48.7),
            (0.43, 1.25, 0.5),
            (0.3, 0.85, 0.4),
        ] {
            assert_eq!(target(initial, maximum, 0.1, "pageup"), Some(expected));
        }
        assert_eq!(target(0.5, 1.25, 0.1, "end"), Some(1.2));
        assert_eq!(target(1.2, 1.25, 0.1, "pageup"), None);
        assert_eq!(target(0.2, 1.0, 0.0005, "pageup"), Some(0.3));
        assert_eq!(target(0., 1., 0.0005, "left"), None);
    }
}
