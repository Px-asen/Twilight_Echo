//! The original CSS transition clocks, including reversal shortening and staggered layers.
use std::time::Instant;
use twilight_ui::CubicBezier;

const SOFT: CubicBezier = CubicBezier {
    x1: 0.22,
    y1: 1.,
    x2: 0.36,
    y2: 1.,
};
const EASE: CubicBezier = CubicBezier {
    x1: 0.25,
    y1: 0.1,
    x2: 0.25,
    y2: 1.,
};

struct Track {
    from: f32,
    to: f32,
    reverse_start: f32,
    shortening: f32,
    start: Instant,
    delay: f32,
    duration: f32,
    curve: CubicBezier,
}
impl Track {
    fn new(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            reverse_start: value,
            shortening: 1.,
            start: now,
            delay: 0.,
            duration: 0.,
            curve: SOFT,
        }
    }
    fn progress(&self, now: Instant) -> f32 {
        if self.duration <= 0. {
            return 1.;
        }
        self.curve.sample(
            ((now.saturating_duration_since(self.start).as_secs_f32() * 1000. - self.delay)
                / self.duration)
                .clamp(0., 1.),
        )
    }
    fn value(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * self.progress(now)
    }
    fn active(&self, now: Instant) -> bool {
        self.from != self.to
            && now.saturating_duration_since(self.start).as_secs_f32() * 1000.
                < self.delay + self.duration
    }
    fn target(&mut self, to: f32, duration: f32, delay: f32, curve: CubicBezier, now: Instant) {
        let value = self.value(now);
        let reversing = self.active(now) && to == self.reverse_start;
        let shortening = if reversing {
            (self.progress(now) * self.shortening + 1. - self.shortening)
                .abs()
                .min(1.)
        } else {
            1.
        };
        self.reverse_start = if reversing { self.to } else { value };
        self.from = value;
        self.to = to;
        self.shortening = shortening;
        self.start = now;
        self.duration = duration * shortening;
        self.delay = delay;
        self.curve = curve;
        if duration <= 0. {
            self.from = to;
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(super) struct Pose {
    pub surface: f32,
    pub summary_alpha: f32,
    pub summary_transform: f32,
    pub panel_alpha: f32,
    pub panel_transform: f32,
    pub artwork_alpha: f32,
    pub artwork_transform: f32,
}
pub(super) struct Motion {
    tracks: [Track; 7],
}
impl Motion {
    pub fn new(now: Instant) -> Self {
        Self {
            tracks: [0., 1., 0., 0., 0., 0., 0.].map(|value| Track::new(value, now)),
        }
    }
    pub fn target(&mut self, open: bool, scale: f64, now: Instant) {
        let target = if open { 1. } else { 0. };
        let timing = if open {
            [
                (target, 520., 0., SOFT),
                (0., 100., 0., EASE),
                (1., 280., 0., SOFT),
                (1., 220., 240., EASE),
                (1., 460., 0., SOFT),
                (1., 220., 160., EASE),
                (1., 500., 100., SOFT),
            ]
        } else {
            [
                (target, 520., 0., SOFT),
                (1., 140., 300., EASE),
                (0., 360., 0., SOFT),
                (0., 160., 0., EASE),
                (0., 400., 0., SOFT),
                (0., 160., 0., EASE),
                (0., 320., 0., SOFT),
            ]
        };
        for (track, (target, duration, delay, curve)) in self.tracks.iter_mut().zip(timing) {
            track.target(
                target,
                duration * scale as f32,
                delay * scale as f32,
                curve,
                now,
            );
        }
    }
    pub fn pose(&self, now: Instant) -> Pose {
        let [
            surface,
            summary_alpha,
            summary_transform,
            panel_alpha,
            panel_transform,
            artwork_alpha,
            artwork_transform,
        ] = self.tracks.each_ref().map(|track| track.value(now));
        Pose {
            surface,
            summary_alpha,
            summary_transform,
            panel_alpha,
            panel_transform,
            artwork_alpha,
            artwork_transform,
        }
    }
    pub fn active(&self, now: Instant) -> bool {
        self.tracks.iter().any(|track| track.active(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn original_chromium_phase_values_and_reversal_remain_continuous() {
        let start = Instant::now();
        let mut motion = Motion::new(start);
        motion.target(true, 1., start);
        let at = |ms| start + Duration::from_millis(ms);
        let early = motion.pose(at(80));
        assert!((early.surface - (1. - 39.206 / 90.)).abs() < 0.0003);
        assert!((early.summary_alpha - 0.0243746).abs() < 0.0003);
        assert_eq!(early.panel_alpha, 0.);
        assert_eq!(motion.pose(at(240)).panel_alpha, 0.);
        assert!((motion.pose(at(320)).panel_alpha - 0.627321).abs() < 0.0003);
        let held = motion.pose(at(160));
        motion.target(false, 1., at(160));
        assert_eq!(motion.pose(at(160)).surface, held.surface);
        assert!((motion.pose(at(240)).surface - (1. - 62.5031 / 90.)).abs() < 0.0004);
        assert_eq!(motion.pose(at(680)).surface, 0.);
        assert_eq!(motion.pose(at(680)).summary_alpha, 1.);
    }
    #[test]
    fn reduced_motion_settles_all_layers_and_full_collapse_has_original_delay() {
        let start = Instant::now();
        let mut motion = Motion::new(start);
        motion.target(true, 0., start);
        let opened = motion.pose(start);
        assert_eq!(
            (
                opened.surface,
                opened.summary_alpha,
                opened.panel_alpha,
                opened.artwork_alpha
            ),
            (1., 0., 1., 1.)
        );
        assert!(!motion.active(start));
        motion.target(false, 1., start);
        let at = |ms| start + Duration::from_millis(ms);
        assert!((motion.pose(at(80)).surface - (1. - 50.794 / 90.)).abs() < 0.0003);
        assert!((motion.pose(at(80)).panel_alpha - 0.197597).abs() < 0.0003);
        assert_eq!(motion.pose(at(300)).summary_alpha, 0.);
        assert_eq!(motion.pose(at(440)).summary_alpha, 1.);
    }
}
