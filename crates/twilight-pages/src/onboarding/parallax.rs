//! CSS transform transition shared by the two pointer-reactive welcome layers.
//! The form, hit targets and focus ring stay in the unchanged coordinate space.
use gpui::{App, Window, prelude::*};
use std::{cell::RefCell, rc::Rc, time::Instant};
use twilight_ui::{ActiveThemeState, CubicBezier};

struct Transition {
    from: [f32; 2],
    target: [f32; 2],
    start: Instant,
}
impl Transition {
    fn rest(now: Instant) -> Self {
        Self {
            from: [0.; 2],
            target: [0.; 2],
            start: now,
        }
    }
    fn sample(&self, now: Instant, ease: CubicBezier) -> [f32; 2] {
        let t = ease.sample(now.duration_since(self.start).as_secs_f32() / 0.9);
        std::array::from_fn(|i| self.from[i] + (self.target[i] - self.from[i]) * t)
    }
    fn retarget(&mut self, target: [f32; 2], now: Instant, ease: CubicBezier) {
        if target != self.target {
            self.from = self.sample(now, ease);
            self.target = target;
            self.start = now;
        }
    }
}
pub(super) fn follow(enabled: bool, w: &mut Window, cx: &mut App) -> [f32; 2] {
    let now = Instant::now();
    let cell = w
        .use_keyed_state("welcome-pointer-transition", cx, |_, _| {
            Rc::new(RefCell::new(Transition::rest(now)))
        })
        .read(cx)
        .clone();
    let mut s = cell.borrow_mut();
    if !enabled {
        *s = Transition::rest(now);
        return [0.; 2];
    }
    let theme = ActiveThemeState::global(cx);
    let ease = theme
        .runtime
        .css_variables
        .get("--te-ease-out-quint")
        .map(|v| twilight_ui::theme_cx::parse_css_easing(v))
        .unwrap_or(CubicBezier {
            x1: 0.22,
            y1: 1.,
            x2: 0.36,
            y2: 1.,
        });
    if w.is_window_hovered() {
        let p = w.mouse_position();
        let v = w.viewport_size();
        s.retarget(
            [
                (p.x.as_f32() / v.width.as_f32().max(1.) - 0.5).clamp(-0.5, 0.5),
                (p.y.as_f32() / v.height.as_f32().max(1.) - 0.5).clamp(-0.5, 0.5),
            ],
            now,
            ease,
        );
    }
    let out = s.sample(now, ease);
    if out != s.target && w.is_visible() {
        w.request_animation_frame()
    }
    out
}
