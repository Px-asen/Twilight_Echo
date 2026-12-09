//! Rhine 0.2.9 reader clock and native range semantics.
use std::time::{Duration, Instant};
use twilight_core::{PlaybackClockSnapshot, PlaybackTransportState};

pub(super) const THUMB: f32 = 16.;

pub(super) fn range_value(value: f64, duration: f64) -> f64 {
    let max = duration.max(1.);
    ((value.clamp(0., max) * 100.).round() / 100.).min((max * 100.).floor() / 100.)
}

pub(super) fn key_value(key: &str, value: f64, duration: f64) -> Option<f64> {
    let next = match key {
        "left" | "down" => value - 0.01,
        "right" | "up" => value + 0.01,
        "pageup" => value + duration.max(1.) / 10.,
        "pagedown" => value - duration.max(1.) / 10.,
        "home" => 0.,
        "end" => duration.max(1.),
        _ => return None,
    };
    Some(range_value(next, duration))
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    pub value: f64,
    initial: f64,
    grab_offset: f32,
}
impl Drag {
    pub fn begin(x: f32, bounds: [f32; 2], value: f64, duration: f64) -> Self {
        let value = range_value(value, duration);
        let center = bounds[0]
            + THUMB / 2.
            + (value / duration.max(1.)) as f32 * (bounds[1] - THUMB).max(1.);
        let on_thumb = (x - center).abs() <= THUMB / 2.;
        let mut drag = Self {
            value,
            initial: value,
            grab_offset: if on_thumb { x - center } else { 0. },
        };
        if !on_thumb {
            drag.move_to(x, bounds, duration);
        }
        drag
    }
    pub fn move_to(&mut self, x: f32, bounds: [f32; 2], duration: f64) {
        let ratio = ((x - self.grab_offset - bounds[0] - THUMB / 2.) / (bounds[1] - THUMB).max(1.))
            .clamp(0., 1.);
        self.value = range_value(f64::from(ratio) * duration.max(1.), duration);
    }
    pub fn committed(self) -> Option<f64> {
        (self.value != self.initial).then_some(self.value)
    }
}

pub(super) struct Clock {
    occurrence: Option<String>,
    time: f64,
    stamp: Instant,
    rate: f64,
    running: bool,
    duration: f64,
    last_sample: f64,
    seek_until: Option<Instant>,
}
impl Default for Clock {
    fn default() -> Self {
        Self {
            occurrence: None,
            time: 0.,
            stamp: Instant::now(),
            rate: 1.,
            running: false,
            duration: 0.,
            last_sample: -1.,
            seek_until: None,
        }
    }
}
impl Clock {
    pub fn sample(
        &mut self,
        occurrence: Option<&str>,
        clock: Option<&PlaybackClockSnapshot>,
        now: Instant,
    ) {
        let changed = self.occurrence.as_deref() != occurrence;
        let position = clock.map_or(0., |c| c.position.max(0.));
        let rate = clock.map_or(1., |c| c.rate);
        let running = occurrence.is_some()
            && clock.is_some_and(|c| c.state == PlaybackTransportState::Playing && !c.needs_resync);
        self.duration = clock.map_or(0., |c| c.duration.max(0.));
        if !changed
            && self.seek_until.is_some_and(|until| now < until)
            && (position - self.at(now)).abs() > 0.8
        {
            return;
        }
        if changed || position != self.last_sample || running != self.running || rate != self.rate {
            self.time = position;
            self.stamp = now;
        }
        self.occurrence = occurrence.map(str::to_owned);
        self.last_sample = position;
        self.running = running;
        self.rate = rate;
        if changed {
            self.seek_until = None;
        }
    }
    pub fn at(&self, now: Instant) -> f64 {
        let position = self.time
            + if self.running {
                now.duration_since(self.stamp).as_secs_f64() * self.rate
            } else {
                0.
            };
        if self.duration > 0. {
            position.min(self.duration)
        } else {
            position
        }
        .max(0.)
    }
    pub fn seek(&mut self, seconds: f64, now: Instant) {
        self.time = seconds.max(0.);
        self.stamp = now;
        self.seek_until = Some(now + Duration::from_millis(700));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_keyboard_steps_and_limits() {
        for (key, expected) in [
            ("right", 13.01),
            ("left", 12.99),
            ("up", 13.01),
            ("down", 12.99),
            ("home", 0.),
            ("end", 240.),
            ("pageup", 37.),
            ("pagedown", 0.),
        ] {
            assert_eq!(key_value(key, 13., 240.), Some(expected));
        }
        assert_eq!(key_value("right", 240., 240.), Some(240.));
        assert_eq!(range_value(240., 239.995), 239.99);
    }
    #[test]
    fn source_thumb_grab_does_not_seek_and_track_points_match_chromium() {
        let bounds = [669.09375, 670.609375];
        let center = bounds[0] + 8. + 13. / 240. * (bounds[1] - 16.);
        let mut grab = Drag::begin(center + 3., bounds, 13., 240.);
        assert_eq!(grab.value, 13.);
        assert_eq!(grab.committed(), None);
        grab.move_to(center + 3. + 25., bounds, 240.);
        assert!(grab.committed().unwrap() > 13.);
        let mut track = Drag::begin(837., bounds, 13., 240.);
        assert_eq!(track.value, 58.63);
        track.move_to(1172., bounds, 240.);
        assert_eq!(track.committed(), Some(181.45));
        track.move_to(bounds[0] - 100., bounds, 240.);
        assert_eq!(track.value, 0.);
        track.move_to(bounds[0] + bounds[1] + 100., bounds, 240.);
        assert_eq!(track.value, 240.);
    }
    #[test]
    fn source_clock_keeps_seek_during_late_sample_then_accepts_new_clock() {
        let now = Instant::now();
        let mut c = Clock::default();
        c.occurrence = Some("a".into());
        c.time = 13.;
        c.duration = 240.;
        c.last_sample = 13.;
        c.seek(181.45, now);
        // No host snapshot changes while dragging; only committing sets this clock.
        assert_eq!(c.at(now), 181.45);
        let mut sample = PlaybackClockSnapshot {
            track_id: "t".into(),
            epoch: 1,
            position: 18.,
            duration: 240.,
            rate: 1.,
            state: PlaybackTransportState::Paused,
            revision: 1,
            sampled_at_ms: 0,
            source: twilight_core::PlaybackSampleSource::NativeTimePos,
            needs_resync: false,
        };
        c.sample(Some("a"), Some(&sample), now + Duration::from_millis(699));
        assert_eq!(c.at(now), 181.45);
        c.sample(Some("a"), Some(&sample), now + Duration::from_millis(701));
        assert_eq!(c.at(now + Duration::from_millis(701)), 18.);
        c.seek(90., now + Duration::from_secs(1));
        sample.position = 0.;
        c.sample(Some("b"), Some(&sample), now + Duration::from_millis(1001));
        assert_eq!(c.at(now + Duration::from_millis(1001)), 0.);
    }
}
