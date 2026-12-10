//! Rhine 0.2.9 title grammar and interruptible 460 ms rolling glyph state.
use unicode_script::{Script, UnicodeScript};

pub(super) const DURATION: f32 = 0.460;
const INACTIVE_LIMIT: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Parts<'a> {
    pub main: &'a str,
    pub translation: &'a str,
}

fn js_space(c: char) -> bool {
    matches!(c, '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// Match E5's final non-nested parentheses and Unicode Script=Han conditions.
/// The original title is retained verbatim whenever the split does not apply.
pub(super) fn split(title: &str) -> Parts<'_> {
    let value = title.trim_matches(js_space);
    let fallback = Parts {
        main: title,
        translation: "",
    };
    let Some(close) = value.chars().last().filter(|c| matches!(c, ')' | '）')) else {
        return fallback;
    };
    let body = &value[..value.len() - close.len_utf8()];
    let Some((index, open)) = body.char_indices().rfind(|(_, c)| matches!(c, '(' | '（')) else {
        return fallback;
    };
    let main = &body[..index];
    let translation = &body[index + open.len_utf8()..];
    let han = |s: &str| s.chars().any(|c| c.script() == Script::Han);
    if main.is_empty()
        || main
            .chars()
            .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
        || translation.is_empty()
        || translation
            .chars()
            .any(|c| matches!(c, '(' | ')' | '（' | '）'))
        || !han(main)
        || !translation.chars().any(|c| c.is_ascii_alphabetic())
        || han(translation)
    {
        return fallback;
    }
    Parts {
        main: main.trim_matches(js_space),
        translation: translation.trim_matches(js_space),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Main,
    Translation,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Glyph {
    pub key: String,
    pub text: String,
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub tracking: f32,
}
impl Glyph {
    fn same_face(&self, other: &Self) -> bool {
        self.text == other.text
            && self.size == other.size
            && self.tracking == other.tracking
            && self.height == other.height
            && self.kind == other.kind
    }
    fn blank(&self) -> Self {
        Self {
            text: String::new(),
            width: 0.,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Layout {
    pub size: f32,
    pub height: f32,
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug)]
struct Motion<const N: usize> {
    start: [f32; N],
    velocity: [f32; N],
    target: [f32; N],
    elapsed: f32,
}
impl<const N: usize> Motion<N> {
    fn new(value: [f32; N]) -> Self {
        Self {
            start: value,
            velocity: [0.; N],
            target: value,
            elapsed: DURATION,
        }
    }
    fn sample(&self) -> ([f32; N], [f32; N]) {
        if !self.moving() {
            return (self.target, [0.; N]);
        }
        let t = (self.elapsed / DURATION).max(0.);
        let decay = (-10. * t).exp();
        let mut value = [0.; N];
        let mut velocity = [0.; N];
        for i in 0..N {
            let delta = self.start[i] - self.target[i];
            let h = self.velocity[i] * DURATION + 10. * delta;
            value[i] = self.target[i] + (delta + h * t) * decay;
            velocity[i] = (h - 10. * (delta + h * t)) * decay / DURATION;
        }
        (value, velocity)
    }
    fn set(&mut self, value: [f32; N]) {
        *self = Self::new(value);
    }
    fn move_from(&mut self, target: [f32; N], value: [f32; N], velocity: [f32; N]) {
        self.start = value;
        self.target = target;
        self.velocity = std::array::from_fn(|i| {
            let limit = (value[i] - target[i]).abs().max(1.) * 12. / DURATION;
            velocity[i].clamp(-limit, limit)
        });
        self.elapsed = if (0..N)
            .all(|i| (value[i] - target[i]).abs() < 0.001 && self.velocity[i].abs() < 0.001)
        {
            DURATION
        } else {
            0.
        };
    }
    fn target(&mut self, target: [f32; N], animate: bool) {
        if self.target == target {
            return;
        }
        if animate {
            let (value, velocity) = self.sample();
            self.move_from(target, value, velocity);
        } else {
            self.set(target);
        }
    }
    fn tick(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.)).min(DURATION);
    }
    fn moving(&self) -> bool {
        self.elapsed < DURATION
    }
    fn finish(&mut self) {
        self.set(self.target);
    }
}

#[derive(Clone, Debug)]
struct Slot {
    glyph: Glyph,
    active: bool,
    faces: Vec<Glyph>,
    roll: Motion<1>,
    position: Motion<2>,
    viewport: Motion<1>,
}
impl Slot {
    fn new(glyph: &Glyph) -> Self {
        Self {
            glyph: glyph.clone(),
            active: false,
            faces: vec![glyph.blank()],
            roll: Motion::new([0.]),
            position: Motion::new([glyph.x, glyph.y]),
            viewport: Motion::new([glyph.height]),
        }
    }
    fn replace(&mut self, next: Glyph, animate: bool) {
        if !animate {
            self.faces = vec![next];
            self.roll.set([0.]);
            return;
        }
        let ([position], [velocity]) = self.roll.sample();
        let position = position.max(0.);
        let visible = self.viewport.sample().0[0];
        let mut offsets = Vec::with_capacity(self.faces.len());
        let mut offset = 0.;
        for face in &self.faces {
            offsets.push(offset);
            offset += face.height;
        }
        let first = offsets
            .partition_point(|v| *v <= position)
            .saturating_sub(1);
        let mut retained = vec![self.faces[first].clone()];
        for (face, start) in self.faces.iter().zip(&offsets).skip(first + 1) {
            if *start >= position + visible - 0.001 {
                break;
            }
            retained.push(face.clone());
        }
        if !retained.last().is_some_and(|face| face.same_face(&next)) {
            retained.push(next);
        }
        let target = retained
            .iter()
            .take(retained.len() - 1)
            .map(|f| f.height)
            .sum::<f32>();
        let start = (position - offsets[first]).max(0.).min(target);
        self.faces = retained;
        self.roll.move_from(
            [target],
            [start],
            [velocity.max(0.).min((target - start) * 10. / DURATION)],
        );
    }
    fn finish(&mut self) {
        self.position.finish();
        self.viewport.finish();
        self.roll.set([0.]);
        self.faces = vec![if self.active {
            self.glyph.clone()
        } else {
            self.glyph.blank()
        }];
    }
}

#[derive(Clone, Debug)]
pub(super) struct PaintSlot {
    pub key: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub roll: f32,
    pub faces: Vec<Glyph>,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Frame {
    pub height: f32,
    pub slots: Vec<PaintSlot>,
    pub moving: bool,
}

#[derive(Debug)]
pub(super) struct TitleState {
    title: String,
    layout: Option<Layout>,
    height: Motion<1>,
    slots: Vec<Slot>,
}
impl Default for TitleState {
    fn default() -> Self {
        Self {
            title: String::new(),
            layout: None,
            height: Motion::new([0.]),
            slots: Vec::new(),
        }
    }
}
impl TitleState {
    pub fn suspend(&mut self) {
        self.finish();
        self.title.clear();
        self.layout = None;
    }
    pub fn update(&mut self, title: &str, layout: &Layout, animated: bool, dt: f32) -> Frame {
        self.tick(dt);
        if self.title != title || self.layout.as_ref() != Some(layout) {
            let animate = animated && !self.title.is_empty() && self.title != title;
            for glyph in &layout.glyphs {
                let index = self
                    .slots
                    .iter()
                    .position(|s| s.glyph.key == glyph.key)
                    .unwrap_or_else(|| {
                        self.slots.push(Slot::new(glyph));
                        self.slots.len() - 1
                    });
                let slot = &mut self.slots[index];
                let changed = !slot.active || !slot.glyph.same_face(glyph);
                slot.position.target([glyph.x, glyph.y], animate);
                slot.viewport.target([glyph.height], animate);
                slot.glyph = glyph.clone();
                if changed {
                    slot.replace(glyph.clone(), animate);
                }
                slot.active = true;
            }
            for slot in &mut self.slots {
                if slot.active && !layout.glyphs.iter().any(|g| g.key == slot.glyph.key) {
                    slot.active = false;
                    slot.replace(slot.glyph.blank(), animate);
                }
            }
            self.height.target([layout.height], animate);
            self.title = title.into();
            self.layout = Some(layout.clone());
            if !animate {
                self.finish();
            }
        } else if !animated {
            self.finish();
        }
        self.frame()
    }
    fn tick(&mut self, dt: f32) {
        self.height.tick(dt);
        for slot in &mut self.slots {
            slot.position.tick(dt);
            slot.viewport.tick(dt);
            slot.roll.tick(dt);
            if !slot.roll.moving() {
                slot.faces = vec![if slot.active {
                    slot.glyph.clone()
                } else {
                    slot.glyph.blank()
                }];
                slot.roll.set([0.]);
            }
        }
        if !self.moving() {
            self.finish();
        }
    }
    pub fn finish(&mut self) {
        self.height.finish();
        for slot in &mut self.slots {
            slot.finish();
        }
        let mut remove = self
            .slots
            .iter()
            .filter(|s| !s.active)
            .count()
            .saturating_sub(INACTIVE_LIMIT);
        self.slots.retain(|s| {
            if !s.active && remove > 0 {
                remove -= 1;
                false
            } else {
                true
            }
        });
    }
    fn moving(&self) -> bool {
        self.height.moving()
            || self
                .slots
                .iter()
                .any(|s| s.roll.moving() || s.position.moving() || s.viewport.moving())
    }
    fn frame(&self) -> Frame {
        Frame {
            height: self.height.sample().0[0],
            moving: self.moving(),
            slots: self
                .slots
                .iter()
                .filter(|s| s.active || s.roll.moving())
                .map(|s| {
                    let [x, y] = s.position.sample().0;
                    PaintSlot {
                        key: s.glyph.key.clone(),
                        x,
                        y,
                        width: s
                            .faces
                            .iter()
                            .map(|f| f.width)
                            .fold(s.glyph.width, f32::max)
                            + 0.3,
                        height: s.viewport.sample().0[0],
                        roll: s.roll.sample().0[0],
                        faces: s.faces.clone(),
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bilingual_grammar_preserves_full_title_and_han_extensions() {
        for (title, main, translation) in [
            (
                "晨雾之中的回声 (Echoes in Morning Mist)",
                "晨雾之中的回声",
                "Echoes in Morning Mist",
            ),
            ("夜航（Night Voyage）", "夜航", "Night Voyage"),
            ("𠀀 (Beyond)", "𠀀", "Beyond"),
            ("\u{feff}  星河 (Starlight)  ", "星河", "Starlight"),
            ("中文 (English）", "中文", "English"),
        ] {
            assert_eq!(split(title), Parts { main, translation });
        }
        for title in [
            "远方（现场录音）",
            "Quiet Rooms (Live)",
            "中文 (An Echo (Live))",
            "ひかり (Hikari)",
            "风起（2026）",
            "中文\n名称 (English)",
            "  English only  ",
            "中文 (English 和中文)",
        ] {
            assert_eq!(
                split(title),
                Parts {
                    main: title,
                    translation: ""
                }
            );
        }
    }
    #[test]
    fn retarget_preserves_position_and_velocity_then_finishes_exactly() {
        let mut motion = Motion::new([0., 2.]);
        motion.target([50., 30.], true);
        motion.tick(0.1);
        let before = motion.sample();
        motion.target([80., 10.], true);
        let after = motion.sample();
        for i in 0..2 {
            assert!((before.0[i] - after.0[i]).abs() < 0.0001);
            assert!((before.1[i] - after.1[i]).abs() < 0.001);
        }
        motion.tick(DURATION);
        assert_eq!(motion.sample(), ([80., 10.], [0., 0.]));
    }
    fn layout(text: &str) -> Layout {
        Layout {
            size: 25.,
            height: 35.,
            glyphs: vec![Glyph {
                key: "main:0:0".into(),
                text: text.into(),
                kind: Kind::Main,
                x: 0.,
                y: 0.,
                width: 25.,
                height: 35.,
                size: 25.,
                tracking: -0.6,
            }],
        }
    }
    #[test]
    fn interrupted_reel_keeps_visible_faces_and_reduced_motion_completes() {
        let mut state = TitleState::default();
        assert!(!state.update("甲", &layout("甲"), true, 0.).moving);
        state.update("乙", &layout("乙"), true, 0.);
        let before = state.update("乙", &layout("乙"), true, 0.1);
        let after = state.update("丙", &layout("丙"), true, 0.);
        assert!((before.slots[0].roll - after.slots[0].roll).abs() < 0.001);
        assert_eq!(after.slots[0].faces[0].text, before.slots[0].faces[0].text);
        assert_eq!(after.slots[0].faces.last().unwrap().text, "丙");
        let done = state.update("丙", &layout("丙"), false, 0.);
        assert!(!done.moving);
        assert_eq!(done.slots[0].faces.len(), 1);
        assert_eq!(done.slots[0].faces[0].text, "丙");
        assert_eq!(done.slots[0].roll, 0.);
    }
}
