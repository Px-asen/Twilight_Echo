//! The three LEDs use the original CSS durations and negative delays, not a
//! shared wall-clock sine wave. A pause/unmount ends this animation instance.
use std::sync::LazyLock;
use twilight_theme::native_style::{Element, ElementTree, NativeStylesheet, keyframes::Effect};
static BOUNCE: LazyLock<[Effect; 3]> = LazyLock::new(|| {
    let css = include_str!("../../../src/renderer/src/mini-player/MiniPlayer.css");
    let sheet = NativeStylesheet::parse(css).expect("bundled MiniPlayer.css");
    let mut tree = ElementTree::default();
    let parent = tree.push(Element::new("div", &["mini-equalizer", "active"]), None);
    let bars: [usize; 3] =
        std::array::from_fn(|_| tree.push(Element::new("span", &[]), Some(parent)));
    tree.index_children(parent);
    bars.map(|n| {
        sheet
            .compute(&tree, n, &Default::default())
            .animations
            .into_iter()
            .find(|e| e.name == "mini-equalizer-bounce")
            .expect("equalizer bounce")
    })
});
pub(super) const PAUSED: [f32; 3] = [0.45, 0.8, 0.6];
pub(super) fn sample(elapsed: f32) -> [f32; 3] {
    std::array::from_fn(|i| {
        BOUNCE[i]
            .sample(elapsed, [2., 10.], [0., 0.])
            .transform
            .expect("scaleY")[3]
    })
}
#[derive(Clone, Copy)]
pub(super) struct Fade {
    from: f32,
    to: f32,
    start: u64,
    duration: f32,
}
impl Fade {
    fn at(self, now: u64) -> f32 {
        if self.duration <= 0. {
            return self.to;
        }
        let ease = twilight_ui::CubicBezier {
            x1: 0.25,
            y1: 0.1,
            x2: 0.25,
            y2: 1.,
        };
        self.from
            + (self.to - self.from)
                * ease.sample(now.saturating_sub(self.start) as f32 / self.duration)
    }
    pub fn sample(slot: &mut Option<Self>, playing: bool, full: bool, now: u64) -> f32 {
        let target = if playing { 1. } else { 0.5 };
        let s = slot.get_or_insert(Self {
            from: target,
            to: target,
            start: now,
            duration: 0.,
        });
        if s.to != target || !full {
            let v = s.at(now);
            *s = Self {
                from: v,
                to: target,
                start: now,
                duration: if full {
                    300. * (target - v).abs() / 0.5
                } else {
                    0.
                },
            };
        }
        s.at(now)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_delays_and_each_alternate_clock_are_preserved() {
        assert_eq!(
            BOUNCE
                .each_ref()
                .map(|e| (e.duration_ms.round() as i32, e.delay_ms.round() as i32)),
            [(1000, 0), (720, -300), (880, -550)]
        );
        assert!((sample(0.)[0] - 0.25).abs() < 0.0001);
        assert!(sample(0.)[2] > sample(0.)[1]);
        for (i, t) in [1000., 420., 330.].into_iter().enumerate() {
            assert!((sample(t)[i] - 1.).abs() < 0.001);
        }
        assert_eq!(sample(0.)[0], sample(2000.)[0]);
    }
}
