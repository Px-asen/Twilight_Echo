use std::time::{Duration, Instant};
use twilight_gpu_fx::lyric_fx::cubic_bezier;
#[derive(Clone, Copy, Debug)]
pub(in crate::playing_music) struct Paint {
    pub opacity: f32,
    pub zoom: f32,
    pub y: f32,
}
const REST: Paint = Paint {
    opacity: 1.,
    zoom: 1.,
    y: 0.,
};
#[derive(Clone, Copy)]
struct Leg {
    start: Instant,
    from: Paint,
    entering: bool,
}
#[derive(Default)]
pub(in crate::playing_music) struct Switch {
    pub displayed: bool,
    want: bool,
    leg: Option<Leg>,
}
impl Switch {
    fn pose(start: bool, full: bool) -> Paint {
        Paint {
            opacity: 0.,
            zoom: if !full {
                1.
            } else if start {
                0.97
            } else {
                0.975
            },
            y: if !full {
                0.
            } else if start {
                16.
            } else {
                -12.
            },
        }
    }
    fn durations(enter: bool, full: bool) -> (u64, u64) {
        if !full {
            (80, 80)
        } else if enter {
            (220, 280)
        } else {
            (140, 180)
        }
    }
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
    fn at(l: Leg, now: Instant, full: bool) -> Paint {
        let t = now.saturating_duration_since(l.start).as_secs_f64() * 1000.;
        let (a, d) = Self::durations(l.entering, full);
        let ease = |duration: u64| {
            cubic_bezier(0.23, 1., 0.32, 1., (t / duration as f64).clamp(0., 1.)) as f32
        };
        let end = if l.entering {
            REST
        } else {
            Self::pose(false, full)
        };
        let u = ease(d);
        Paint {
            opacity: Self::lerp(l.from.opacity, end.opacity, ease(a)),
            zoom: Self::lerp(l.from.zoom, end.zoom, u),
            y: Self::lerp(l.from.y, end.y, u),
        }
    }
    pub fn frame(&mut self, want: bool, full: bool, off: bool, now: Instant) -> Option<Paint> {
        if off {
            self.displayed = want;
            self.want = want;
            self.leg = None;
            return None;
        }
        if self.want != want {
            let from = self.leg.map_or(REST, |l| Self::at(l, now, full));
            self.want = want;
            self.leg = Some(Leg {
                start: now,
                from,
                entering: want == self.displayed,
            });
        }
        while let Some(l) = self.leg {
            let done = l.start + Duration::from_millis(Self::durations(l.entering, full).1);
            if now < done {
                return Some(Self::at(l, now, full));
            }
            if l.entering {
                self.leg = None
            } else {
                self.displayed = self.want;
                self.leg = Some(Leg {
                    start: done,
                    from: Self::pose(true, full),
                    entering: true,
                });
            }
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaving_finishes_before_the_new_surface_enters() {
        let now = Instant::now();
        let mut s = Switch::default();
        assert!(s.frame(true, true, false, now).is_some());
        let out = s
            .frame(true, true, false, now + Duration::from_millis(110))
            .unwrap();
        assert!(!s.displayed && out.opacity < 0.1 && out.y < 0.);
        let start = s
            .frame(true, true, false, now + Duration::from_millis(180))
            .unwrap();
        assert!(s.displayed);
        assert_eq!((start.opacity, start.zoom, start.y), (0., 0.97, 16.));
        assert!(
            s.frame(true, true, false, now + Duration::from_millis(461))
                .is_none()
        );
    }
    #[test]
    fn reversal_and_accessibility_modes_do_not_flash_the_other_page() {
        let t = Instant::now();
        let mut s = Switch::default();
        s.frame(true, false, false, t);
        let mid = s
            .frame(true, false, false, t + Duration::from_millis(32))
            .unwrap();
        assert_eq!((mid.zoom, mid.y), (1., 0.));
        let reversed = s
            .frame(false, false, false, t + Duration::from_millis(32))
            .unwrap();
        assert_eq!(reversed.opacity, mid.opacity);
        assert!(!s.displayed);
        assert!(s.frame(true, false, true, t).is_none());
        assert!(s.displayed)
    }
}
