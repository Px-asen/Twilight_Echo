//! Per-window motion policy and interruptible CSS transitions for native controls.
use crate::{ActiveThemeState, CubicBezier};
use gpui::{prelude::*, *};
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct Timing {
    pub duration: f32,
    pub delay: f32,
    pub curve: CubicBezier,
}
impl Default for Timing {
    fn default() -> Self {
        Self {
            duration: 0.,
            delay: 0.,
            curve: CubicBezier {
                x1: 0.25,
                y1: 0.1,
                x2: 0.25,
                y2: 1.,
            },
        }
    }
}
pub struct Tween<T> {
    from: T,
    target: T,
    started: Instant,
    timing: Timing,
}
impl<T: Copy + PartialEq> Tween<T> {
    pub fn new(value: T, now: Instant) -> Self {
        Self {
            from: value,
            target: value,
            started: now,
            timing: Timing::default(),
        }
    }
    fn progress(&self, now: Instant) -> f32 {
        if self.timing.duration <= 0. {
            1.
        } else {
            ((now.duration_since(self.started).as_secs_f32() - self.timing.delay)
                / self.timing.duration)
                .clamp(0., 1.)
        }
    }
    /// A new timing cannot affect the current sample once this target is reached.
    pub fn is_settled_at(&self, target: T, now: Instant) -> bool {
        self.target == target && self.progress(now) >= 1.
    }
    pub fn sample(
        &mut self,
        target: T,
        mut timing: Timing,
        now: Instant,
        mix: impl Fn(T, T, f32) -> T,
    ) -> (T, bool) {
        let progress = self.progress(now);
        let eased = self.timing.curve.sample(progress);
        let mut value = mix(self.from, self.target, eased);
        if self.target != target {
            // Reversing a running hover returns from the visible intermediate
            // color without spending a new full duration on the shorter path.
            if target == self.from && progress < 1. {
                timing.duration *= eased;
            }
            self.from = value;
            self.target = target;
            self.started = now;
            self.timing = timing;
        }
        if timing.duration <= 0. {
            value = target;
            self.from = target;
            self.target = target;
            self.timing = timing;
        }
        (value, self.from != self.target && self.progress(now) < 1.)
    }
}
#[derive(Default)]
struct Policy(std::collections::HashMap<WindowId, u32>);
impl Global for Policy {}
pub fn set_policy(w: &Window, tier: u32, cx: &mut App) {
    cx.default_global::<Policy>()
        .0
        .insert(w.window_handle().window_id(), tier);
}
/// Effective motion tier for feedback rendered inside the same shell window.
pub fn policy(w: &Window, cx: &App) -> u32 {
    if let Some(tier) = cx
        .try_global::<Policy>()
        .and_then(|p| p.0.get(&w.window_handle().window_id()))
    {
        return *tier;
    }
    match ActiveThemeState::for_window(w, cx)
        .and_then(|t| t.runtime.data_attributes.get("data-te-motion"))
        .map(String::as_str)
    {
        Some("off") => 0,
        Some("reduced") => 120,
        Some("full") => 280,
        _ if cx.reduce_motion() => 120,
        _ => 280,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[core::prelude::v1::test]
    fn settled_requires_the_same_target_and_a_finished_delay_and_transition() {
        let start = Instant::now();
        let mut tween = Tween::new(0., start);
        let timing = Timing { duration: 0.25, delay: 0.125, ..Default::default() };
        let mix = |a: f32, b, t| a + (b - a) * t;
        assert!(tween.is_settled_at(0., start));
        assert!(!tween.is_settled_at(1., start));
        tween.sample(1., timing, start, mix);
        for ms in [50, 125, 250, 374] {
            assert!(!tween.is_settled_at(1., start + Duration::from_millis(ms)));
        }
        let end = start + Duration::from_millis(375);
        assert!(tween.is_settled_at(1., end));
        assert!(!tween.is_settled_at(0., end));
        tween.sample(0., timing, end, mix);
        let during = end + Duration::from_millis(200);
        assert!(!tween.is_settled_at(0., during));
        assert_eq!(tween.sample(0., Timing::default(), during, mix), (0., false));
        assert!(tween.is_settled_at(0., during));
    }
}
