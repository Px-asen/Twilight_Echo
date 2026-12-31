use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{prelude::*, *};
use twilight_ui::CubicBezier;

#[derive(Default)]
pub(super) struct SidebarMotion {
    pub frame_time: Rc<Cell<Option<Instant>>>,
    pub slide: Fade,
    pub labels: Fade,
    pub first: Rc<Cell<Option<ScenePaintMark>>>,
    pub last: Rc<Cell<Option<ScenePaintMark>>>,
    pub painted_x: f32,
    pub leaving: Option<Rc<ScenePaintSnapshot>>,
}
#[derive(Default)]
pub(super) struct Fade {
    pub position: f32,
    target: Option<bool>,
    from: f32,
    transition: Option<(Instant, f32, CubicBezier)>,
}

impl Fade {
    pub fn step(&mut self, open: bool, now: Instant, duration_ms: f32, ease: CubicBezier) -> bool {
        let destination = if open { 1. } else { 0. };
        if self.target.is_none() || duration_ms <= 0. {
            self.position = destination;
            self.target = Some(open);
            self.transition = None;
            return false;
        }
        if let Some((start, ms, curve)) = self.transition {
            let t = now.duration_since(start).as_secs_f32() * 1000. / ms;
            let to = if self.target == Some(true) { 1. } else { 0. };
            if t >= 1. {
                self.position = to;
                self.transition = None;
            } else {
                self.position = self.from + (to - self.from) * curve.sample(t);
            }
        }
        if self.target != Some(open) {
            self.from = self.position;
            self.target = Some(open);
            // CSS reversing shortening factor: only traverse the remaining distance.
            let ms = duration_ms * (destination - self.from).abs();
            self.transition = (ms > 0.).then_some((now, ms, ease));
        }
        self.transition.is_some()
    }
}

impl SidebarMotion {
    // A responsive page can retry layout before paint. Advancing the slide on
    // each retry changes the measured width again and prevents convergence.
    pub fn sample_time(&self, now: Instant) -> Instant {
        let time = self.frame_time.get().unwrap_or(now);
        self.frame_time.set(Some(time));
        time
    }

    pub fn mark(slot: Rc<Cell<Option<ScenePaintMark>>>) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |_, _, w, _| slot.set(Some(w.scene_paint_mark())),
        )
        .absolute()
        .inset_0()
    }
}
// Mark only the actual text glyphs, never the row fill, icon or keyboard outline.
pub(super) fn label(title: &str, alpha: Option<f32>) -> AnyElement {
    let text = SharedString::from(title.to_owned()).into_any_element();
    match alpha {
        Some(alpha) => LabelInk { text, alpha }.into_any_element(),
        None => text,
    }
}
struct LabelInk {
    text: AnyElement,
    alpha: f32,
}
impl Element for LabelInk {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.text.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        w.paint_retained_ink(self.alpha, |w| self.text.paint(w, cx))
    }
}
#[cfg(test)]
mod tests {
    use super::{CubicBezier, Fade, Instant};
    use std::time::Duration;
    #[test]
    fn retries_share_the_slide_time_until_paint() {
        let motion = super::SidebarMotion::default();
        let start = Instant::now();
        let later = start + Duration::from_millis(6);
        assert_eq!(motion.sample_time(start), start);
        assert_eq!(motion.sample_time(later), start);
        motion.frame_time.take();
        assert_eq!(motion.sample_time(later), later);
    }

    #[test]
    fn cold_open_is_settled_and_reversal_traverses_only_the_remaining_distance() {
        let mut s = Fade::default();
        let t = Instant::now();
        let curve = CubicBezier {
            x1: 0.22,
            y1: 1.,
            x2: 0.36,
            y2: 1.,
        };
        assert!(!s.step(true, t, 280., curve));
        assert_eq!(s.position, 1.);
        assert!(s.step(false, t, 280., curve));
        let mid = t + Duration::from_millis(80);
        s.step(false, mid, 280., curve);
        let position = s.position;
        assert!(position > 0. && position < 1.);
        assert!(s.step(true, mid, 280., curve));
        assert_eq!(s.position, position);
        assert!(!s.step(true, mid + Duration::from_millis(280), 280., curve));
        assert!(!s.step(false, mid + Duration::from_millis(290), 0., curve));
        assert_eq!(s.position, 0.);
    }
}
