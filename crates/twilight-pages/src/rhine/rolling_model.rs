//! Pinned rolling-number direct-text and decimal wheels, independent of GPUI.
use std::collections::BTreeMap;
pub(super) const DURATION: f32 = 0.460;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Glyph {
    pub key: String,
    pub text: String,
    pub x: f32,
    pub width: f32,
    pub digit: Option<u8>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Layout {
    pub text: String,
    pub width: f32,
    pub height: f32,
    pub signature: String,
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug)]
struct Track {
    start: f32,
    target: f32,
    velocity: f32,
    elapsed: f32,
    duration: f32,
    delay: f32,
    entry: bool,
}
impl Track {
    fn fixed(value: f32) -> Self {
        Self {
            start: value,
            target: value,
            velocity: 0.,
            elapsed: 0.,
            duration: 0.,
            delay: 0.,
            entry: false,
        }
    }
    fn at(&self, t: f32) -> f32 {
        if t >= 1. {
            return self.target;
        }
        let delta = self.start - self.target;
        self.target + (delta + (self.velocity * self.duration + 10. * delta) * t) * (-10. * t).exp()
    }
    fn sample(&self) -> (f32, f32) {
        if !self.moving() {
            return (self.target, 0.);
        }
        if self.elapsed < self.delay {
            return (self.start, 0.);
        }
        let mut time = (self.elapsed - self.delay) / self.duration;
        if self.entry {
            time = ((time - 0.14) / 0.86).max(0.);
        }
        // The original generic rolling library samples 49 points and reads
        // the piecewise-linear velocity when an animation is interrupted.
        let position = time.clamp(0., 1.) * 48.;
        let i = position.floor().min(47.);
        let a = self.at(i / 48.);
        let b = self.at((i + 1.) / 48.);
        let rate = if self.entry { 0.86 } else { 1. };
        (
            a + (b - a) * (position - i),
            (b - a) * 48. / (self.duration * rate),
        )
    }
    fn to(&mut self, value: f32, duration: f32) {
        let (at, velocity) = self.sample();
        self.from(at, value, velocity, duration);
    }
    fn from(&mut self, start: f32, target: f32, velocity: f32, duration: f32) {
        let duration = if (start - target).abs() < 0.00001 && velocity.abs() < 0.00001 {
            0.
        } else {
            duration
        };
        let limit = (start - target).abs().max(1.) * 12. / duration.max(0.00001);
        *self = Self {
            start,
            target,
            velocity: velocity.clamp(-limit, limit),
            elapsed: 0.,
            duration,
            delay: 0.,
            entry: false,
        };
    }
    fn moving(&self) -> bool {
        self.elapsed < self.duration + self.delay
    }
    fn tick(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.)).min(self.duration + self.delay);
    }
    fn finish(&mut self) {
        *self = Self::fixed(self.target);
    }
}

fn digit_target(current: f32, digit: u8, direction: i8) -> f32 {
    let mut target = (current / 10.).floor() * 10. + digit as f32;
    if direction > 0 && target < current - 0.001 {
        target += 10.;
    } else if direction < 0 && target > current + 0.001 {
        target -= 10.;
    } else if direction == 0 {
        target += ((current - target) / 10.).round() * 10.;
    }
    target
}

#[derive(Clone, Debug)]
struct Slot {
    glyph: Glyph,
    x: Track,
    opacity: Track,
    roll: Track,
    entry: Track,
    faces: Vec<String>,
    exiting: bool,
}
impl Slot {
    fn new(glyph: &Glyph, animated: bool) -> Self {
        let mut s = Self {
            glyph: glyph.clone(),
            x: Track::fixed(glyph.x),
            opacity: Track::fixed(if animated { 0. } else { 1. }),
            roll: Track::fixed(glyph.digit.map_or(0., |d| d as f32)),
            entry: Track::fixed(0.),
            faces: vec![glyph.text.clone()],
            exiting: false,
        };
        if animated {
            s.opacity.to(1., DURATION);
            s.entry.from(1., 0., 0., DURATION);
            s.entry.entry = true;
        }
        s
    }
    fn text_at(&self, index: i32) -> String {
        if self.glyph.digit.is_some() {
            index.rem_euclid(10).to_string()
        } else {
            self.faces
                .get(index.rem_euclid(self.faces.len() as i32) as usize)
                .cloned()
                .unwrap_or_default()
        }
    }
    fn retarget(&mut self, glyph: &Glyph, direction: i8) {
        self.x.to(glyph.x, DURATION);
        if self.exiting {
            self.opacity.to(1., DURATION);
        }
        self.exiting = false;
        if self.glyph.text != glyph.text {
            let (at, velocity) = self.roll.sample();
            if let Some(digit) = glyph.digit {
                self.roll
                    .from(at, digit_target(at, digit, direction), velocity, DURATION);
            } else {
                let first = at.floor() as i32;
                let fraction = at - at.floor();
                let mut faces = vec![self.text_at(first)];
                if fraction > 0.00001 {
                    faces.push(self.text_at(first + 1));
                }
                if faces.last() != Some(&glyph.text) {
                    faces.push(glyph.text.clone());
                }
                let target = (faces.len() - 1) as f32;
                self.faces = faces;
                self.roll.from(
                    fraction,
                    target,
                    velocity.max(0.).min((target - fraction) * 10. / DURATION),
                    DURATION,
                );
            }
        }
        self.glyph = glyph.clone();
    }
    fn tick(&mut self, dt: f32) {
        self.x.tick(dt);
        self.opacity.tick(dt);
        self.roll.tick(dt);
        self.entry.tick(dt);
        if !self.roll.moving() && self.glyph.digit.is_none() {
            self.faces = vec![self.glyph.text.clone()];
            self.roll = Track::fixed(0.);
        }
    }
    fn moving(&self) -> bool {
        self.x.moving() || self.opacity.moving() || self.roll.moving() || self.entry.moving()
    }
    fn finish(&mut self) {
        self.x.finish();
        self.opacity.finish();
        self.roll.finish();
        self.entry.finish();
        if self.glyph.digit.is_none() {
            self.faces = vec![self.glyph.text.clone()];
            self.roll = Track::fixed(0.);
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Face {
    pub text: String,
    pub y: f32,
}
#[derive(Clone, Debug)]
pub(super) struct PaintSlot {
    pub key: String,
    pub x: f32,
    pub width: f32,
    pub opacity: f32,
    pub faces: Vec<Face>,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Frame {
    pub width: f32,
    pub height: f32,
    pub moving: bool,
    pub slots: Vec<PaintSlot>,
}
#[derive(Default)]
pub(super) struct State {
    layout: Option<Layout>,
    slots: BTreeMap<String, Slot>,
}
impl State {
    pub fn update(&mut self, layout: &Layout, enabled: bool, direction: i8, dt: f32) -> Frame {
        for slot in self.slots.values_mut() {
            slot.tick(dt);
        }
        self.slots.retain(|_, s| !s.exiting || s.opacity.moving());
        let same_style = self
            .layout
            .as_ref()
            .is_some_and(|old| old.signature == layout.signature && old.height == layout.height);
        let animated = enabled && same_style;
        let direction = if direction == 0 && layout.glyphs.iter().all(|g| g.digit.is_some()) {
            self.layout.as_ref().map_or(0, |old| {
                match layout
                    .text
                    .parse::<u64>()
                    .unwrap_or(0)
                    .cmp(&old.text.parse::<u64>().unwrap_or(0))
                {
                    std::cmp::Ordering::Greater => 1,
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                }
            })
        } else {
            direction
        };
        if self.layout.as_ref() != Some(layout) {
            if !animated {
                self.slots.clear();
            }
            for glyph in &layout.glyphs {
                if let Some(slot) = self.slots.get_mut(&glyph.key) {
                    slot.retarget(glyph, direction);
                } else {
                    self.slots
                        .insert(glyph.key.clone(), Slot::new(glyph, animated));
                }
            }
            for (key, slot) in &mut self.slots {
                if !layout.glyphs.iter().any(|g| &g.key == key) && !slot.exiting {
                    slot.exiting = true;
                    slot.opacity.to(0., DURATION * 0.65);
                }
            }
            self.layout = Some(layout.clone());
        }
        if !enabled {
            for slot in self.slots.values_mut() {
                slot.finish();
            }
            self.slots.retain(|_, s| !s.exiting);
        }
        Frame {
            width: layout.width,
            height: layout.height,
            moving: self.slots.values().any(Slot::moving),
            slots: self
                .slots
                .iter()
                .map(|(key, slot)| {
                    let (at, _) = slot.roll.sample();
                    let entry = slot.entry.sample().0;
                    let first = at.floor() as i32;
                    let faces = (first..=first + 1)
                        .filter_map(|index| {
                            let y = (index as f32 - at + entry) * layout.height;
                            (y < layout.height && y + layout.height > 0.).then(|| Face {
                                text: slot.text_at(index),
                                y,
                            })
                        })
                        .collect();
                    PaintSlot {
                        key: key.clone(),
                        x: slot.x.sample().0,
                        width: slot.glyph.width,
                        opacity: slot.opacity.sample().0.clamp(0., 1.),
                        faces,
                    }
                })
                .collect(),
        }
    }
    pub fn clear(&mut self) {
        self.slots.clear();
        self.layout = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layout(text: &str, digits: bool) -> Layout {
        Layout {
            text: text.into(),
            width: text.chars().count() as f32 * 10.,
            height: 20.,
            signature: "fixed".into(),
            glyphs: text
                .chars()
                .enumerate()
                .map(|(i, c)| Glyph {
                    key: if digits {
                        format!("digit:{}", text.len() - i - 1)
                    } else {
                        format!("char:{i}")
                    },
                    text: c.to_string(),
                    x: i as f32 * 10.,
                    width: 10.,
                    digit: digits.then(|| c.to_digit(10).unwrap() as u8),
                })
                .collect(),
        }
    }
    #[test]
    fn decimal_wheels_cross_zero_in_the_requested_direction() {
        assert_eq!(digit_target(9., 0, 1), 10.);
        assert_eq!(digit_target(0., 9, -1), -1.);
        assert_eq!(digit_target(9.4, 9, -1), 9.);
        let mut s = State::default();
        s.update(&layout("09", true), true, 1, 0.);
        s.update(&layout("10", true), true, 1, 0.);
        let intermediate = s.update(&layout("10", true), true, 1, 0.1);
        assert!(intermediate.moving);
        s.update(&layout("09", true), true, -1, 0.);
        let done = s.update(&layout("09", true), true, -1, DURATION);
        assert!(!done.moving);
        assert_eq!(done.slots[0].faces[0].text, "9");
    }
    #[test]
    fn direct_reverse_reuses_visible_faces_and_resize_settles() {
        let mut s = State::default();
        s.update(&layout("A", false), true, 1, 0.);
        s.update(&layout("B", false), true, 1, 0.);
        let before = s.update(&layout("B", false), true, 1, 0.1);
        let after = s.update(&layout("A", false), true, 1, 0.);
        assert_eq!(before.slots[0].faces[0].text, after.slots[0].faces[0].text);
        assert!((before.slots[0].faces[0].y - after.slots[0].faces[0].y).abs() < 0.001);
        let mut resized = layout("A", false);
        resized.height = 24.;
        assert!(!s.update(&resized, true, 1, 0.).moving);
        s.update(&layout("B", false), true, 1, 0.);
        assert!(!s.update(&layout("B", false), false, 1, 0.).moving);
    }
    #[test]
    fn interrupted_tracks_keep_sampled_position_and_velocity() {
        let mut t = Track::fixed(0.);
        t.to(10., DURATION);
        t.tick(0.137);
        let before = t.sample();
        t.to(-4., DURATION);
        let after = t.sample();
        assert!((before.0 - after.0).abs() < 0.0001);
        // Source reads the finite slope of its first sampled segment after retarget.
        assert!(after.1.is_finite());
        assert!(before.1 > 0.);
        t.tick(DURATION);
        assert_eq!(t.sample(), (-4., 0.));
    }
}
