//! Vue's keyed out-in metadata transition. Replacing an in-flight destination
//! keeps only the latest requested song, never a queue of stale titles.
use std::time::Instant;
use twilight_model::MotionPreference;
use twilight_ui::CubicBezier;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Meta {
    pub key: Option<String>,
    pub title: String,
    pub artist: String,
    pub available: bool,
    pub liked: bool,
    pub busy: bool,
}
#[derive(Clone, Copy, Debug)]
enum Stage {
    Rest,
    Leave { since: f64, a: f32, y: f32 },
    Enter { since: f64 },
}
impl Default for Stage {
    fn default() -> Self {
        Self::Rest
    }
}
#[derive(Default)]
pub(super) struct Swap {
    shown: Option<Meta>,
    stage: Stage,
}
type Mode = MotionPreference;
const EASE: CubicBezier = CubicBezier {
    x1: 0.25,
    y1: 0.1,
    x2: 0.25,
    y2: 1.,
};
const OUT: CubicBezier = CubicBezier {
    x1: 0.22,
    y1: 1.,
    x2: 0.36,
    y2: 1.,
};
const STRONG: CubicBezier = CubicBezier {
    x1: 0.23,
    y1: 1.,
    x2: 0.32,
    y2: 1.,
};
impl Stage {
    fn pose(self, t: f64, m: Mode) -> (f32, f32, bool) {
        match self {
            Self::Rest => (1., 0., false),
            Self::Leave { since, a, y } => {
                let ms = (t - since) as f32;
                let reduced = m == Mode::Reduced;
                let dur = if reduced { 120. } else { 140. };
                let p = if reduced { STRONG } else { EASE }.sample(ms / dur);
                (
                    a * (1. - p),
                    if reduced { 0. } else { y + (-3. - y) * p },
                    ms >= dur,
                )
            }
            Self::Enter { since } => {
                let ms = (t - since) as f32;
                if m == Mode::Reduced {
                    (STRONG.sample(ms / 120.), 0., ms >= 120.)
                } else {
                    (
                        EASE.sample(ms / 260.),
                        6. * (1. - OUT.sample(ms / 360.)),
                        ms >= 360.,
                    )
                }
            }
        }
    }
}
impl Swap {
    pub(super) fn sample(&mut self, next: Meta, t: f64, m: Mode) -> (Meta, f32, f32, bool, bool) {
        if m == Mode::Off || self.shown.is_none() {
            let changed = self.shown.as_ref().is_some_and(|v| v.key != next.key);
            self.shown = Some(next.clone());
            self.stage = Stage::Rest;
            return (next, 1., 0., false, changed);
        }
        let changed = self.shown.as_ref().unwrap().key != next.key;
        if changed && !matches!(self.stage, Stage::Leave { .. }) {
            let (a, y, _) = self.stage.pose(t, m);
            self.stage = Stage::Leave { since: t, a, y };
        } else if !changed && !matches!(self.stage, Stage::Leave { .. }) {
            self.shown = Some(next.clone());
        }
        let mut mounted = false;
        if self.stage.pose(t, m).2 {
            match self.stage {
                Stage::Leave { since, .. } => {
                    self.shown = Some(next);
                    self.stage = Stage::Enter {
                        since: since + if m == Mode::Reduced { 120. } else { 140. },
                    };
                    mounted = true;
                }
                Stage::Enter { .. } => self.stage = Stage::Rest,
                _ => {}
            }
        }
        let (a, y, _) = self.stage.pose(t, m);
        (
            self.shown.clone().unwrap(),
            a,
            y,
            !matches!(self.stage, Stage::Rest),
            mounted,
        )
    }
}
#[cfg(feature = "visual-tests")]
pub struct MetaCaptureTime(pub f64);
#[cfg(feature = "visual-tests")]
impl gpui::Global for MetaCaptureTime {}
pub(super) fn clock(_cx: &gpui::App) -> f64 {
    #[cfg(feature = "visual-tests")]
    if let Some(t) = _cx.try_global::<MetaCaptureTime>() {
        return t.0;
    }
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}
#[cfg(test)]
mod tests {
    use super::*;
    fn meta(k: &str) -> Meta {
        Meta {
            key: Some(k.into()),
            title: k.into(),
            ..Default::default()
        }
    }
    #[test]
    fn switching_early_replaces_destination_and_leaves_transport_current() {
        let mut s = Swap::default();
        let a = meta("A");
        let b = meta("B");
        let c = meta("C");
        assert_eq!(s.sample(a.clone(), 0., Mode::Full).1, 1.);
        assert_eq!(s.sample(b, 50., Mode::Full).0.title, "A");
        assert_eq!(s.sample(c.clone(), 120., Mode::Full).0.title, "A");
        let (shown, alpha, y, _, mounted) = s.sample(c.clone(), 190., Mode::Full);
        assert_eq!(
            (shown.title.as_str(), alpha, y, mounted),
            ("C", 0., 6., true)
        );
        assert_eq!(s.sample(c, 550., Mode::Full).1, 1.);
    }
}
