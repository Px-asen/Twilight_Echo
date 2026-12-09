//! CSS transitions of the cover stage and PlayingMvBackdrop's independently mounted dock.
use std::time::Instant;
use twilight_ui::CubicBezier;
const STRONG: CubicBezier = CubicBezier {
    x1: 0.23,
    y1: 1.,
    x2: 0.32,
    y2: 1.,
};
#[derive(Default)]
struct Scalar {
    value: f32,
    target: Option<f32>,
    flight: Option<Flight>,
}
struct Flight {
    start: Instant,
    from: f32,
    ms: f32,
    reverse_target: f32,
    factor: f32,
}
impl Scalar {
    fn snap(&mut self, target: f32) {
        self.value = target;
        self.target = Some(target);
        self.flight = None;
    }
    fn tick(&mut self, to: f32, ms: f32, now: Instant) -> bool {
        let Some(old) = self.target else {
            self.snap(to);
            return false;
        };
        if ms <= 0. {
            self.snap(to);
            return false;
        }
        let mut progress = 1.;
        if let Some(f) = &self.flight {
            let t = now.saturating_duration_since(f.start).as_secs_f32() * 1000. / f.ms;
            if t >= 1. {
                self.value = old;
                self.flight = None
            } else {
                progress = STRONG.sample(t);
                self.value = f.from + (old - f.from) * progress;
            }
        }
        if to != old {
            let factor = self
                .flight
                .as_ref()
                .filter(|f| f.reverse_target == to)
                .map_or(1., |f| {
                    (progress * f.factor + 1. - f.factor).abs().clamp(0., 1.)
                });
            self.target = Some(to);
            self.flight = (self.value != to && factor > 0.).then_some(Flight {
                start: now,
                from: self.value,
                ms: ms * factor,
                factor,
                reverse_target: old,
            });
        }
        self.flight.is_some()
    }
    fn clock(&self, now: Instant) -> Option<[f32; 3]> {
        self.flight.as_ref().map(|f| {
            [
                now.saturating_duration_since(f.start).as_secs_f32() * 1000.,
                f.from,
                f.ms,
            ]
        })
    }
}
#[derive(Default)]
pub(super) struct Cinema {
    stage: Scalar,
    pub hidden: f32,
}
impl Cinema {
    pub fn clock(&self, now: Instant) -> Option<[f32; 3]> {
        self.stage.clock(now)
    }
    pub fn frame(&mut self, target: bool, full: bool, off: bool, now: Instant) -> bool {
        let moving = self.stage.tick(
            if target { 1. } else { 0. },
            if off {
                0.
            } else if full {
                320.
            } else {
                100.
            },
            now,
        );
        self.hidden = self.stage.value;
        moving
    }
}
#[derive(Default)]
pub(super) struct Dock {
    present: bool,
    reveal: bool,
    clearance: f32,
    opacity: Scalar,
    bottom: Scalar,
    pill: Scalar,
    hover: Option<twilight_shell::control_transition::Tween<f32>>,
}
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(super) struct DockPose {
    pub mount: bool,
    pub showing: bool,
    pub controls: bool,
    pub hover: f32,
    pub moving: bool,
    pub opacity: f32,
    pub y: f32,
    pub bottom: f32,
    pub pill_opacity: f32,
    pub pill_y: f32,
    pub clocks: [Option<[f32; 3]>; 3],
}
impl Dock {
    pub fn frame(
        &mut self,
        show: bool,
        reveal: bool,
        bar: f32,
        full: bool,
        off: bool,
        hover: bool,
        now: Instant,
    ) -> DockPose {
        let duration = |ms| {
            if off {
                0.
            } else if full {
                ms
            } else {
                120.
            }
        };
        if show {
            self.reveal = reveal;
            self.clearance = if reveal {
                (bar + 20.).clamp(112., 144.)
            } else {
                28.
            };
            // Vue creates a fresh element when an exiting v-if is reinserted.
            // Its children already have their current chrome state on first paint.
            if !self.present {
                self.hover = None;
                self.opacity.snap(0.);
                self.bottom.snap(self.clearance);
                self.pill.snap(if reveal { 1. } else { 0. });
            }
        }
        self.present = show;
        let presence = self
            .opacity
            .tick(if show { 1. } else { 0. }, duration(260.), now);
        // While the Vue transition class is present, the later CSS declaration
        // selects opacity/transform only; ordinary bottom transitions resume afterwards.
        let lift = self.bottom.tick(
            self.clearance,
            if presence { 0. } else { duration(240.) },
            now,
        );
        let pill = self
            .pill
            .tick(if self.reveal { 1. } else { 0. }, duration(220.), now);
        let (hover, hovering) = self
            .hover
            .get_or_insert_with(|| twilight_shell::control_transition::Tween::new(0., now))
            .sample(
                if hover { 1. } else { 0. },
                twilight_shell::control_transition::Timing {
                    duration: if full && !off { 160. } else { 0. },
                    ..Default::default()
                },
                now,
                |a, b, t| a + (b - a) * t,
            );
        DockPose {
            hover,
            mount: show || presence,
            showing: show,
            controls: show && reveal,
            moving: presence || lift || pill || hovering,
            opacity: self.opacity.value,
            y: if full {
                10. * (1. - self.opacity.value)
            } else {
                0.
            },
            bottom: self.bottom.value,
            pill_opacity: self.pill.value,
            pill_y: if full || off {
                10. * (1. - self.pill.value)
            } else {
                0.
            },
            clocks: [
                self.opacity.clock(now),
                self.bottom.clock(now),
                self.pill.clock(now),
            ],
        }
    }
}

/// The video element can be removed immediately on unload while the backdrop
/// (including its scrim and the outgoing dock) continues to fade as one group.
#[derive(Default)]
pub(super) struct Media {
    group: Scalar,
    picture: Scalar,
    tint: Scalar,
}
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(super) struct MediaPose {
    pub mount: bool,
    pub moving: bool,
    pub group: f32,
    pub picture: f32,
    pub tint: f32,
    pub clocks: [Option<[f32; 3]>; 3],
}
impl Media {
    pub fn frame(
        &mut self,
        ready: bool,
        cinema: bool,
        dark_text: bool,
        full: bool,
        off: bool,
        now: Instant,
    ) -> MediaPose {
        let d = |ms| {
            if off {
                0.
            } else if full {
                ms
            } else {
                120.
            }
        };
        let g = self.group.tick(if ready { 1. } else { 0. }, d(480.), now);
        let v = self
            .picture
            .tick(if cinema { 1. } else { 0.24 }, d(420.), now);
        let s = self.tint.tick(
            if !cinema && dark_text {
                1.
            } else {
                0.
            },
            d(420.),
            now,
        );
        // CSS interpolates the black/white scrim in Oklab. For neutral colors
        // the lightness cubed is its linear RGB intensity.
        let linear = self.tint.value.powi(3);
        let tint = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        };
        MediaPose {
            mount: ready || g,
            moving: g || v || s,
            group: self.group.value,
            picture: self.picture.value,
            tint: tint.clamp(0., 1.),
            clocks: [
                self.group.clock(now),
                self.picture.clock(now),
                self.tint.clock(now),
            ],
        }
    }
}
