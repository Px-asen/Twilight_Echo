//! The blog island's CSS transition clocks: 440ms morph `cubic-bezier(.32,.72,0,1)`,
//! 220ms open `ease` fades, and reversal shortening. On close the content fades out
//! first (160ms), then the shell morphs (440ms), and the compact content fades back in.
use std::time::Instant;
use twilight_ui::CubicBezier;

const MORPH: CubicBezier = CubicBezier {
    x1: 0.32,
    y1: 0.72,
    x2: 0.,
    y2: 1.,
};
const EASE: CubicBezier = CubicBezier {
    x1: 0.25,
    y1: 0.1,
    x2: 0.25,
    y2: 1.,
};

const MORPH_MS: f32 = 440.;
const FADE_MS: f32 = 220.;
const COLLAPSE_FADE_MS: f32 = 160.;
/// Expanded content stays fully transparent while the shell morphs, then the
/// compact pill content fades in only after the morph has settled.
const COLLAPSE_SUMMARY_DELAY_MS: f32 = COLLAPSE_FADE_MS + MORPH_MS;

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
            curve: MORPH,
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
    fn snap_to(&mut self, value: f32, now: Instant) {
        *self = Self::new(value, now);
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
        if !open {
            // Leaving while opening could leave the compact summary partially visible.
            // Hide it at once; the expanded panel is still the visible layer during the
            // closing fade, and this track fades back in only after the shell settles.
            self.tracks[1].snap_to(0., now);
        }
        // [target, duration, delay, curve] for each pose channel.
        // Open: summary opacity clears with a 60ms delay; the panel and artwork start
        // after 40ms; transforms morph over 440ms and opacities ease over 220ms.
        // Close: all expanded content fades out first while the shell holds its size;
        // only after the fade finishes do the morph channels start. The compact summary
        // stays hidden until the shell has fully settled, then fades in.
        let timing = if open {
            [
                (target, MORPH_MS, 0., MORPH),
                (0., FADE_MS, 60., EASE),
                (1., MORPH_MS, 0., MORPH),
                (1., FADE_MS, 40., EASE),
                (1., MORPH_MS, 40., MORPH),
                (1., FADE_MS, 40., EASE),
                (1., MORPH_MS, 40., MORPH),
            ]
        } else {
            [
                (target, MORPH_MS, COLLAPSE_FADE_MS, MORPH),
                (1., FADE_MS, COLLAPSE_SUMMARY_DELAY_MS, EASE),
                (0., MORPH_MS, COLLAPSE_FADE_MS, MORPH),
                (0., COLLAPSE_FADE_MS, 0., EASE),
                (0., MORPH_MS, COLLAPSE_FADE_MS, MORPH),
                (0., COLLAPSE_FADE_MS, 0., EASE),
                (0., MORPH_MS, COLLAPSE_FADE_MS, MORPH),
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
    fn blog_phase_values_and_reversal_remain_continuous() {
        let start = Instant::now();
        let mut motion = Motion::new(start);
        motion.target(true, 1., start);
        let at = |ms| start + Duration::from_millis(ms);
        let early = motion.pose(at(80));
        assert!((early.surface - 0.589177).abs() < 0.0004);
        assert!((early.summary_alpha - 0.918735).abs() < 0.0004);
        assert!((early.panel_alpha - 0.254069).abs() < 0.0004);
        assert!((motion.pose(at(120)).panel_alpha - 0.627284).abs() < 0.0004);
        assert!((motion.pose(at(240)).panel_alpha - 0.995326).abs() < 0.0004);
        assert!((motion.pose(at(320)).panel_alpha - 1.0).abs() < 0.0001);
        let held = motion.pose(at(160));
        motion.target(false, 1., at(160));

        // The fade phase keeps the shell at its current size and only fades the
        // expanded panel/artwork out. A partially visible compact summary snaps out.
        let fading = motion.pose(at(240));
        assert_eq!(fading.surface, held.surface);
        assert!((fading.panel_transform - held.panel_transform).abs() < 1e-6);
        assert_eq!(fading.summary_alpha, 0.);
        assert!(fading.panel_alpha > 0. && fading.panel_alpha < held.panel_alpha);

        // 160ms after the close starts the content is gone; only then the morph runs.
        let faded = motion.pose(at(320));
        assert_eq!(faded.panel_alpha, 0.);
        assert_eq!(faded.artwork_alpha, 0.);
        assert_eq!(faded.surface, held.surface);
        let morphing = motion.pose(at(400));
        assert!(morphing.surface < held.surface && morphing.surface > 0.);

        // After the 440ms morph the compact summary fades in at pill size.
        assert_eq!(motion.pose(at(760)).surface, 0.);
        assert_eq!(motion.pose(at(760)).summary_alpha, 0.);
        assert_eq!(motion.pose(at(990)).summary_alpha, 1.);
        assert_eq!(motion.pose(at(990)).panel_alpha, 0.);
        assert!(!motion.active(at(990)));
    }
    #[test]
    fn reduced_motion_settles_all_layers_and_collapse_fades_before_morph() {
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
        let early = motion.pose(at(80));
        assert_eq!(early.surface, 1.);
        assert_eq!(early.summary_alpha, 0.);
        assert!(early.panel_alpha > 0. && early.panel_alpha < 1.);
        assert_eq!(motion.pose(at(160)).panel_alpha, 0.);
        assert_eq!(motion.pose(at(160)).surface, 1.);
        assert!(motion.pose(at(180)).surface < 1.);
        assert_eq!(motion.pose(at(600)).surface, 0.);
        assert_eq!(motion.pose(at(600)).summary_alpha, 0.);
        assert!(motion.pose(at(650)).summary_alpha > 0.);
        assert_eq!(motion.pose(at(830)).summary_alpha, 1.);
        assert_eq!(motion.pose(at(830)).panel_alpha, 0.);
        assert!(!motion.active(at(830)));
    }
}
