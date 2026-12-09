//! The authored film and independently gated live shelf entrance share no clock.
use super::{RhineView, opening_film, view::UiAction};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Film,
    Waiting,
    Entry,
    Reveal,
    Done,
    Error,
}
pub(super) struct Opening {
    phase: Phase,
    pub elapsed: f32,
    pub entry: f32,
    reveal: f32,
    #[cfg(debug_assertions)]
    frozen: bool,
}
impl Default for Opening {
    fn default() -> Self {
        Self {
            phase: Phase::Film,
            elapsed: 0.,
            entry: 1.8,
            reveal: 0.,
            #[cfg(debug_assertions)]
            frozen: false,
        }
    }
}
impl Opening {
    pub fn active(&self) -> bool {
        self.phase != Phase::Done
    }
    pub fn entering(&self) -> bool {
        self.phase == Phase::Entry
    }
    pub fn show_ui(&self) -> bool {
        matches!(self.phase, Phase::Reveal | Phase::Done)
    }
    pub fn ui_opacity(&self) -> f32 {
        if self.phase == Phase::Done {
            return 1.;
        }
        let x = (self.reveal / 0.72).clamp(0., 1.);
        1. - (1. - x).powi(4)
    }
    pub fn skip(&mut self) {
        match self.phase {
            Phase::Film => {
                self.elapsed = 21.92;
                self.phase = Phase::Waiting;
            }
            Phase::Entry => {
                self.entry = 7.;
                self.phase = Phase::Reveal;
                self.reveal = 0.;
            }
            _ => {}
        }
    }
    pub fn retry(&mut self) {
        self.phase = Phase::Waiting;
        self.entry = 1.8;
    }
    pub fn replay_scene(&mut self) {
        self.phase = Phase::Entry;
        self.entry = 1.8;
        self.reveal = 0.;
    }
    pub fn advance(&mut self, dt: f32, ready: bool, error: bool, reduced: bool) {
        #[cfg(debug_assertions)]
        if self.frozen {
            return;
        }
        if error {
            self.phase = Phase::Error;
            return;
        }
        match self.phase {
            Phase::Film => {
                self.elapsed += dt.min(0.05);
                if reduced || self.elapsed >= 21.92 {
                    self.elapsed = 21.92;
                    self.phase = Phase::Waiting;
                }
            }
            Phase::Waiting if ready => {
                self.phase = if reduced { Phase::Done } else { Phase::Entry };
                self.entry = 1.8;
            }
            Phase::Entry => {
                self.entry += dt.min(0.05);
                if reduced || self.entry >= 7. {
                    self.entry = 7.;
                    self.reveal = 0.;
                    self.phase = if reduced { Phase::Done } else { Phase::Reveal };
                }
            }
            Phase::Reveal => {
                self.reveal += dt.min(0.05);
                if reduced || self.reveal >= 0.72 {
                    self.phase = Phase::Done;
                }
            }
            _ => {}
        }
    }
}
impl RhineView {
    /// Samples the actual native opening and GPU scene without wall-clock races.
    /// This controlled capture entry point is excluded from release builds.
    #[cfg(debug_assertions)]
    pub fn capture_opening_sample(&mut self, phase: &str, time: f32, cx: &mut Context<Self>) {
        self.opening.frozen = phase != "resume";
        self.opening.phase = match phase {
            "film" => Phase::Film,
            "waiting" => Phase::Waiting,
            "entry" => Phase::Entry,
            "error" => Phase::Error,
            "reveal" => Phase::Reveal,
            _ => Phase::Done,
        };
        self.opening.elapsed = time;
        self.opening.entry = time;
        self.opening.reveal = time;
        cx.notify();
    }
    pub(super) fn opening_view(&self, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        let ink = rgb(0x080a08);
        if self.opening.phase == Phase::Entry {
            let p = super::view::Palette::from_tone(self.preferences.theme);
            return div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .absolute()
                        .bottom(px(16.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "rhine-opening-skip".into(),
                                        bounds,
                                        cx,
                                    )
                                })
                                .id("rhine-opening-skip")
                                .focusable()
                                .tab_stop(true)
                                .role(Role::Button)
                                .aria_label("跳过进场")
                                .cursor_pointer()
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.act(UiAction::Skip, cx);
                                    cx.stop_propagation();
                                }))
                                .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                        v.act(UiAction::Skip, cx);
                                        w.prevent_default();
                                        cx.stop_propagation();
                                    }
                                }))
                                .min_h(px(44.))
                                .px(px(18.))
                                .py(px(10.))
                                .text_size(px(10.))
                                .line_height(px(14.))
                                .text_color(p.ink)
                                .opacity(0.65)
                                .hover(|s| s.opacity(1.))
                                .focus_visible(move |s| {
                                    s.opacity(1.).border_1().border_color(p.accent)
                                })
                                .child(opening_film::tracking("跳过进场", 10., 14., 1.2, 400.)),
                        ),
                )
                .into_any_element();
        }
        if self.opening.phase == Phase::Reveal {
            return div().absolute().inset_0().into_any_element();
        }
        let failed = self.opening.phase == Phase::Error;
        let mut layer = div().absolute().inset_0().bg(rgb(0xe4e2dc)).text_color(ink);
        if self.opening.phase == Phase::Film {
            layer = layer.child(opening_film::film(self.opening.elapsed, w, h, cx));
        } else {
            layer = layer.child(
                div()
                    .absolute()
                    .top(px(h * 0.5 - 32.))
                    .w_full()
                    .text_center()
                    .child(div().flex().justify_center().child(opening_film::tracking(
                        "TWILIGHT ECHO",
                        (w * 0.04).clamp(24., 44.),
                        52.,
                        3.,
                        700.,
                    )))
                    .child(
                        div()
                            .mt(px(10.))
                            .flex()
                            .justify_center()
                            .child(opening_film::tracking("MUSIC ARCHIVE", 14., 20., 4., 400.)),
                    ),
            );
        }
        let status = if failed {
            format!(
                "音乐库加载失败：{}",
                self.error.as_deref().unwrap_or("音乐库暂时不可用")
            )
        } else if self.ready {
            String::new()
        } else {
            self.status.clone()
        };
        if !status.is_empty() {
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(32.))
                    .right(px(32.))
                    .when(failed, |d| d.top(px(h * 0.5 + 38.)))
                    .when(!failed, |d| d.bottom(px(18.)))
                    .text_size(px(12.))
                    .text_center()
                    .text_color(rgb(0x55574e))
                    .child(status),
            );
        }
        if failed {
            layer = layer.child(
                div()
                    .absolute()
                    .top(px(h * 0.5 + 90.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        self.button("rhine-opening-retry", "重新加载", UiAction::Retry, cx)
                            .px(px(24.))
                            .py(px(12.))
                            .border_1()
                            .border_color(ink),
                    ),
            );
        }
        layer.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Opening, Phase};
    #[test]
    fn readiness_and_skip_keep_the_live_entry_independent() {
        let mut opening = Opening::default();
        opening.skip();
        opening.advance(0.05, false, false, false);
        assert_eq!(opening.phase, Phase::Waiting);
        opening.advance(0.05, true, false, false);
        assert_eq!(opening.phase, Phase::Entry);
        assert_eq!(opening.entry, 1.8);
        opening.skip();
        assert_eq!(opening.phase, Phase::Reveal);
        assert!(opening.active());
        for _ in 0..15 {
            opening.advance(0.05, true, false, false);
        }
        assert_eq!(opening.phase, Phase::Done);
    }
    #[test]
    fn scene_replay_keeps_the_film_clock_and_starts_at_the_array() {
        let mut opening = Opening::default();
        opening.advance(0.05, false, false, false);
        assert_eq!(opening.elapsed, 0.05);
        opening.replay_scene();
        opening.advance(0.05, true, false, false);
        assert_eq!(opening.phase, Phase::Entry);
        assert!((opening.entry - 1.85).abs() < 0.0001);
        assert_eq!(opening.elapsed, 0.05);
    }
}
