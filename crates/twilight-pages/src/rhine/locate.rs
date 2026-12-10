//! The pinned Rhine track reveal: sticky-aware centering, scroll, then two pulses.
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Pending,
    Scroll,
    Highlight,
    Done,
}

#[derive(Clone, Debug)]
struct Motion {
    phase: Phase,
    from: f32,
    target: f32,
    duration: f32,
    elapsed: f32,
    reduced: bool,
}
impl Motion {
    fn pending(reduced: bool) -> Self {
        Self {
            phase: Phase::Pending,
            from: 0.,
            target: 0.,
            duration: 0.,
            elapsed: 0.,
            reduced,
        }
    }
    fn resolve(
        &mut self,
        from: f32,
        row: f32,
        row_height: f32,
        viewport: f32,
        tabs: f32,
        max: f32,
    ) {
        self.from = from;
        self.target =
            (row - tabs - ((viewport - tabs - row_height) * 0.5).max(0.)).clamp(0., max.max(0.));
        self.duration = (0.460 + (self.target - from).abs() * 0.00012).min(0.720);
        self.phase = if self.reduced || (self.target - from).abs() < 1. {
            Phase::Highlight
        } else {
            Phase::Scroll
        };
        self.elapsed = 0.;
    }
    fn advance(&mut self, seconds: f32, speed: f32) -> bool {
        if matches!(self.phase, Phase::Pending | Phase::Done) {
            return false;
        }
        self.elapsed += seconds.max(0.) * if self.reduced { 1. } else { speed };
        if self.phase == Phase::Scroll && self.elapsed >= self.duration {
            // Highlight starts at the frame that completes scrolling, as in rAF.
            self.phase = Phase::Highlight;
            self.elapsed = 0.;
            return true;
        }
        if self.phase == Phase::Highlight && self.elapsed >= if self.reduced { 1.1 } else { 2. } {
            self.phase = Phase::Done;
        }
        false
    }
    fn offset(&self) -> f32 {
        if self.phase != Phase::Scroll {
            return self.target;
        }
        let t = (self.elapsed / self.duration).clamp(0., 1.);
        self.from + (self.target - self.from) * t.powi(3) * (10. - 15. * t + 6. * t * t)
    }
    fn opacity(&self) -> f32 {
        if self.phase != Phase::Highlight {
            return 0.;
        }
        if self.reduced {
            return 1.;
        }
        let t = self.elapsed % 1.;
        if t < 0.32 {
            ease(t / 0.32)
        } else if t < 0.48 {
            1.
        } else if t < 0.88 {
            1. - ease((t - 0.48) / 0.40)
        } else {
            0.
        }
    }
}
// CSS cubic-bezier(0.22, 1, 0.36, 1), evaluated by its time (x) axis.
fn ease(x: f32) -> f32 {
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for _ in 0..18 {
        let t = (lo + hi) * 0.5;
        let v = 3. * (1. - t).powi(2) * t * 0.22 + 3. * (1. - t) * t * t * 0.36 + t * t * t;
        if v < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    1. - (1. - (lo + hi) * 0.5).powi(3)
}

struct Data {
    album: String,
    track: String,
    motion: Motion,
    viewport: [f32; 2],
    last: Instant,
    focus: FocusHandle,
    focus_pending: bool,
}
#[derive(Clone, Default)]
pub(super) struct Locate(Rc<RefCell<Option<Data>>>);
impl Locate {
    pub fn focus_ring(focus: FocusHandle, accent: Hsla) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if focus.is_focused(window) && window.last_input_was_keyboard() {
                    window.paint_quad(quad(
                        bounds.dilate(px(6.)),
                        px(0.),
                        Hsla::transparent_black(),
                        px(2.),
                        accent,
                        BorderStyle::default(),
                    ));
                }
            },
        )
        .absolute()
        .inset_0()
    }
    pub fn request(
        &self,
        album: String,
        track: String,
        reduced: bool,
        viewport: [f32; 2],
        cx: &mut App,
    ) {
        *self.0.borrow_mut() = Some(Data {
            album,
            track,
            motion: Motion::pending(reduced),
            viewport,
            last: Instant::now(),
            focus: cx.focus_handle(),
            focus_pending: false,
        });
    }
    pub fn cancel(&self) {
        if let Some(data) = self.0.borrow_mut().as_mut() {
            data.motion.phase = Phase::Done;
            data.focus_pending = false;
        }
    }
    pub fn active(&self) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|d| d.motion.phase != Phase::Done)
    }
    pub fn target(&self) -> Option<(String, FocusHandle)> {
        self.0
            .borrow()
            .as_ref()
            .map(|d| (d.track.clone(), d.focus.clone()))
    }
    pub fn resolve(&self, row: Bounds<Pixels>, scroll: &ScrollHandle, tabs: f32) {
        let mut state = self.0.borrow_mut();
        let Some(d) = state.as_mut().filter(|d| d.motion.phase == Phase::Pending) else {
            return;
        };
        let from = -scroll.offset().y.as_f32();
        let viewport = scroll.bounds();
        d.motion.resolve(
            from,
            (row.top() - viewport.top()).as_f32() + from,
            row.size.height.as_f32(),
            viewport.size.height.as_f32(),
            tabs,
            scroll.max_offset().y.as_f32(),
        );
        d.last = Instant::now();
        d.focus_pending = d.motion.phase == Phase::Highlight;
    }
    pub fn tick(
        &self,
        album: Option<&str>,
        visible: bool,
        viewport: [f32; 2],
        speed: f32,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut state = self.0.borrow_mut();
        let Some(d) = state.as_mut() else {
            return;
        };
        if album != Some(d.album.as_str()) || !visible || viewport != d.viewport {
            d.motion.phase = Phase::Done;
            d.focus_pending = false;
        }
        let now = Instant::now();
        let elapsed = now.duration_since(d.last).as_secs_f32();
        d.last = now;
        if d.motion.advance(elapsed, speed) {
            d.focus_pending = true;
        }
        if matches!(d.motion.phase, Phase::Scroll | Phase::Highlight) {
            scroll.set_offset(point(scroll.offset().x, px(-d.motion.offset())));
        }
        if d.focus_pending {
            window.focus(&d.focus, cx);
            d.focus_pending = false;
        }
        let focused = d.focus.is_focused(window);
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
            audit.values.insert("rhine-locate".into(), serde_json::json!({"track":d.track,"phase":format!("{:?}",d.motion.phase),"from":d.motion.from,"target":d.motion.target,"duration":d.motion.duration,"elapsed":d.motion.elapsed,"opacity":d.motion.opacity(),"reduced":d.motion.reduced,"focused":focused}).to_string());
        }
    }
    pub fn opacity(&self, track: &str) -> f32 {
        self.0
            .borrow()
            .as_ref()
            .filter(|d| d.track == track)
            .map_or(0., |d| d.motion.opacity())
    }
    pub fn input_layer(&self) -> impl IntoElement {
        let locate = self.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let scroll = locate.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, _| {
                    if phase == DispatchPhase::Capture && bounds.contains(&event.position) {
                        scroll.cancel();
                        window.refresh();
                    }
                });
                let touch = locate.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
                    if phase == DispatchPhase::Capture
                        && event.phase == TouchPhase::Started
                        && bounds.contains(&event.start_position)
                    {
                        touch.cancel();
                        window.refresh();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn centers_below_sticky_tabs_and_clamps_at_both_ends() {
        let mut m = Motion::pending(false);
        m.resolve(0., 1400., 52., 742., 47., 2400.);
        assert!((m.target - 1031.5).abs() < 0.001);
        m.resolve(200., 0., 52., 742., 47., 2400.);
        assert_eq!(m.target, 0.);
        m.resolve(0., 4000., 52., 742., 47., 2400.);
        assert_eq!(m.target, 2400.);
        assert_eq!(m.duration, 0.720);
    }
    #[core::prelude::v1::test]
    fn smooth_scroll_arrives_before_two_complete_pulses() {
        let mut m = Motion::pending(false);
        m.resolve(0., 1400., 52., 742., 47., 2400.);
        m.advance(m.duration * 0.5, 1.);
        assert!((m.offset() - m.target * 0.5).abs() < 0.001);
        assert_eq!(m.opacity(), 0.);
        assert!(m.advance(m.duration * 0.5, 1.));
        m.advance(0.4, 1.);
        assert_eq!(m.opacity(), 1.);
        m.advance(0.53, 1.);
        assert_eq!(m.opacity(), 0.);
        m.advance(0.47, 1.);
        assert_eq!(m.opacity(), 1.);
        m.advance(0.61, 1.);
        assert_eq!(m.phase, Phase::Done);
    }
    #[core::prelude::v1::test]
    fn reduced_hold_uses_wall_clock_and_nearby_track_skips_scroll() {
        let mut m = Motion::pending(true);
        m.resolve(0., 1400., 52., 742., 47., 2400.);
        assert_eq!(m.phase, Phase::Highlight);
        m.advance(1., 8.);
        assert_eq!(m.opacity(), 1.);
        m.advance(0.11, 0.1);
        assert_eq!(m.phase, Phase::Done);
        let mut m = Motion::pending(false);
        m.resolve(0., 0., 52., 742., 47., 2400.);
        assert_eq!(m.phase, Phase::Highlight);
    }
    #[core::prelude::v1::test]
    fn speed_changes_preserve_progress_and_cancel_stops_motion() {
        let mut m = Motion::pending(false);
        m.resolve(0., 1400., 52., 742., 47., 2400.);
        m.advance(0.1, 1.);
        m.advance(0.1, 2.);
        assert!((m.elapsed - 0.3).abs() < 0.001);
        m.phase = Phase::Done;
        m.advance(4., 1.);
        assert!((m.elapsed - 0.3).abs() < 0.001);
        assert_eq!(m.opacity(), 0.);
    }
}
