use crate::surface_motion::{Sample, Trajectory, WindowMotionExt as _};
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc, time::Instant};

#[derive(Clone, Copy)]
struct PaintRecord {
    first: ScenePaintMark,
    last: ScenePaintMark,
    bounds: Bounds<Pixels>,
}
#[derive(Default)]
struct Marks {
    planes: [Option<PaintRecord>; 2],
}

/// The backdrop stays in window coordinates; the panel scales about its own center.
#[derive(Clone)]
pub struct DialogPlanes {
    pose: [f32; 4], // overlay opacity, panel scale, panel y, panel opacity
    marks: Rc<RefCell<Marks>>,
    grouped: bool,
}
impl DialogPlanes {
    pub fn backdrop(&self, element: impl IntoElement) -> AnyElement {
        DialogPlane {
            planes: self.clone(),
            panel: false,
            group: false,
            child: element.into_any_element(),
        }
        .into_any_element()
    }
    pub fn panel(&self, element: impl IntoElement) -> AnyElement {
        DialogPlane {
            planes: self.clone(),
            panel: true,
            group: false,
            child: element.into_any_element(),
        }
        .into_any_element()
    }
    /// Legacy DOM overlays fade as a single composited group. A native dialog
    /// and its ::backdrop instead own independent opacity effects.
    pub fn composite(&self, element: impl IntoElement) -> AnyElement {
        if !self.grouped {
            return element.into_any_element();
        }
        DialogPlane {
            planes: self.clone(),
            panel: false,
            group: true,
            child: element.into_any_element(),
        }
        .into_any_element()
    }
}

struct DialogPlane {
    planes: DialogPlanes,
    panel: bool,
    group: bool,
    child: AnyElement,
}
impl Element for DialogPlane {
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
        (self.child.request_layout(w, cx), ())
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
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let [opacity, scale, y, panel_opacity] = self.planes.pose;
        if self.group {
            return w.paint_opacity_layer(opacity, |w| self.child.paint(w, cx));
        }
        let opacity = if self.planes.grouped { 1. } else { opacity }
            * if self.panel { panel_opacity } else { 1. };
        if self.panel && cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            crate::audit::record("dialog-motion-panel".into(), vec![b], cx);
        }
        let scale = if self.panel { scale } else { 1. };
        let mut draw = |w: &mut Window| {
            let mut child = |w: &mut Window| {
                let first = w.scene_paint_mark();
                self.child.paint(w, cx);
                self.planes.marks.borrow_mut().planes[usize::from(self.panel)] =
                    Some(PaintRecord {
                        first,
                        last: w.scene_paint_mark(),
                        bounds: b,
                    });
            };
            if scale == 1. && (!self.panel || y == 0.) {
                child(w)
            } else {
                w.paint_transformed_layer(b.center(), scale, point(px(0.), px(if self.panel { y } else { 0. })), child)
            }
        };
        if opacity == 1. {
            draw(w)
        } else {
            w.paint_opacity_layer(opacity, draw)
        }
    }
}

type Snapshot = Rc<Vec<(ScenePaintSnapshot, Bounds<Pixels>, bool)>>;
struct Flight {
    start: Instant,
    duration: f32,
    curve: FlightCurve,
}
enum FlightCurve {
    Surface(Trajectory<4>),
    CssOpacity(CssOpacity),
    About([CssOpacity; 4]),
}
impl FlightCurve {
    fn sample(&self, elapsed: f32) -> Sample<4> {
        match self {
            Self::Surface(curve) => curve.sample(elapsed),
            Self::CssOpacity(curve) => Sample::rest([curve.sample(elapsed), 1., 0., 1.]),
            Self::About(curves) => Sample::rest(std::array::from_fn(|i| curves[i].sample(elapsed))),
        }
    }
}
struct CssOpacity {
    from: f32,
    to: f32,
    duration: f32,
    reversing_start: f32,
    shortening: f32,
    soft: bool,
}
impl CssOpacity {
    fn progress(&self, elapsed: f32) -> f32 {
        let phase = if self.duration > 0. { elapsed / self.duration } else { 1. };
        if self.soft {
            crate::CubicBezier { x1: 0.22, y1: 1., x2: 0.36, y2: 1. }.sample(phase)
        } else {
            crate::CubicBezier { x1: 0.25, y1: 0.1, x2: 0.25, y2: 1. }.sample(phase)
        }
    }
    fn sample(&self, elapsed: f32) -> f32 {
        self.from + (self.to - self.from) * self.progress(elapsed)
    }
    fn new(from: f32, to: f32, duration: f32, previous: Option<(&Self, f32)>) -> Self {
        Self::with_easing(from, to, duration, false, previous)
    }
    fn with_easing(from: f32, to: f32, duration: f32, soft: bool, previous: Option<(&Self, f32)>) -> Self {
        // CSS transitions shorten a reversal rather than restarting a full fade.
        let (reversing_start, shortening) = if let Some((old, elapsed)) = previous
            && old.reversing_start == to
        {
            (old.to, (old.progress(elapsed) * old.shortening + 1. - old.shortening).abs().clamp(0., 1.))
        } else { (from, 1.) };
        Self { from, to, duration: duration * shortening, reversing_start, shortening, soft }
    }
}
/// Retains only drawing commands while closing. Inputs, focus handles and callbacks of the old modal are gone.
#[derive(Default)]
pub struct DialogTransition {
    identity: Option<&'static str>,
    visible: bool,
    flight: Option<Flight>,
    pose: [f32; 4],
    marks: Rc<RefCell<Marks>>,
    snapshot: Option<Snapshot>,
    opener: Option<FocusHandle>,
    shield: Option<FocusHandle>,
    mode: u32,
    queue_playlist_mounted: bool,
}
impl DialogTransition {
    pub fn mounted(&self) -> bool {
        self.identity.is_some()
    }
    pub fn reset(&mut self) {
        // The source player bar keeps its lazily mounted queue picker for its lifetime.
        let queue_playlist_mounted = self.queue_playlist_mounted;
        *self = Self { queue_playlist_mounted, ..Self::default() };
    }
    fn grouped(&self) -> bool {
        matches!(self.identity, Some("create-playlist" | "library-inbox" | "queue-playlist" | "search-ncm-picker" | "search-ncm-create" | "about-sponsor" | "about-list" | "about-qq"))
    }
    pub fn holds_native_top_layer(&self)->bool{self.identity.is_some() && !self.grouped()}
    pub fn grouped_planes(&self) -> Option<DialogPlanes> {
        self.planes().filter(|p| p.grouped)
    }
    pub fn planes(&self) -> Option<DialogPlanes> {
        self.visible.then(|| DialogPlanes {
            pose: self.pose,
            marks: self.marks.clone(),
            grouped: self.grouped(),
        })
    }
    fn snapshot(&self, w: &Window) -> Snapshot {
        Rc::new(
            self.marks
                .borrow()
                .planes
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let r = m.as_ref()?;
                    Some((w.snapshot_paint(r.first, r.last)?, r.bounds, i == 1))
                })
                .collect(),
        )
    }
    fn restore(&mut self, fallback: Option<&FocusHandle>, w: &mut Window, cx: &mut App) {
        if self
            .shield
            .as_ref()
            .is_none_or(|h| h.is_focused(w) || w.focused(cx).is_none())
        {
            if let Some(opener) = self
                .opener
                .as_ref()
                .filter(|f| f.is_rendered(w))
                .or_else(|| fallback.filter(|f| f.is_rendered(w)))
            {
                opener.focus(w, cx);
            }
        }
        self.reset();
    }

    /// `mode` is the shell's resolved motion tier: off=0, reduced=120, full=280.
    pub fn update(
        &mut self,
        target: Option<&'static str>,
        mode: u32,
        fallback: Option<&FocusHandle>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.update_scoped(target,mode,fallback,"dialog-motion",w,cx);
    }
    pub fn update_scoped(&mut self,target:Option<&'static str>,mode:u32,fallback:Option<&FocusHandle>,audit_id:&'static str,w:&mut Window,cx:&mut App) {
        let now = Instant::now();
        let about = matches!(target.or(self.identity), Some("about-sponsor" | "about-list" | "about-qq"));
        let css_fade = matches!(target.or(self.identity), Some("queue-playlist"|"search-ncm-picker"|"search-ncm-create"));
        let mode = if !w.is_visible() || !css_fade && !about && w.last_input_was_keyboard() {
            0
        } else {
            mode
        };
        let reduced = mode == 120;
        let scale = if reduced || css_fade { 1. } else if about { 0.98 } else { 0.97 };
        let closed = [0., scale, if about && !reduced { 12. } else { 0. }, if about { 0. } else { 1. }];
        let mut current = self
            .flight
            .as_ref()
            .map(|f| {
                f.curve
                    .sample(now.duration_since(f.start).as_secs_f32() * 1000.)
            })
            .unwrap_or_else(|| Sample::rest(self.pose));
        if current.value[0] < 0. || current.value[0] > 1. {
            current.value[0] = current.value[0].clamp(0., 1.);
            current.velocity[0] = 0.;
        }
        let toggled =
            target.is_some() != self.visible || target.is_some() && target != self.identity;
        if toggled {
            // Vue's Transition has no `appear`: the lazy first mount is immediate.
            let first_queue_mount = target == Some("queue-playlist") && !self.queue_playlist_mounted;
            self.queue_playlist_mounted |= target == Some("queue-playlist");
            let reopen = target.is_some() && target == self.identity;
            if let Some(key) = target {
                if !reopen {
                    if self.identity.is_none() {
                        self.opener = w.focused(cx).or_else(|| fallback.cloned());
                    }
                    current = Sample::rest(closed);
                }
                self.snapshot = None;
                self.shield = None;
                self.marks = Default::default();
                self.identity = Some(key);
            } else {
                if mode != 0 {
                    self.snapshot = Some(self.snapshot(w));
                }
                let f = cx.focus_handle().tab_stop(false);
                f.focus(w, cx);
                self.shield = Some(f);
            }
            self.visible = target.is_some();
            let theme = crate::ActiveThemeState::for_window(w, cx);
            let var = if self.visible {
                "--te-motion-surface-enter"
            } else {
                "--te-motion-surface-exit"
            };
            let authored = theme
                .and_then(|t| t.runtime.css_variables.get(var))
                .and_then(|s| {
                    let s = s.trim();
                    s.strip_suffix("ms")
                        .and_then(|s| s.parse::<f32>().ok())
                        .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|v| v * 1000.))
                });
            let ms = if mode == 0 || first_queue_mount {
                0.
            } else if about {
                if reduced { 0.01 } else { 200. }
            } else if css_fade {
                if reduced { 0.01 } else { 180. }
            } else if reduced {
                100.
            } else {
                authored.unwrap_or(if self.visible { 200. } else { 140. })
            };
            let end = if self.visible { [1., 1., 0., 1.] } else { closed };
            self.flight = (ms > 0.).then(|| {
                if about {
                    let curves = std::array::from_fn(|i| {
                        let previous = self.flight.as_ref().and_then(|f| match &f.curve {
                            FlightCurve::About(old) => Some((&old[i], now.duration_since(f.start).as_secs_f32() * 1000.)),
                            _ => None,
                        });
                        let duration = if reduced { 0.01 } else { [200., 220., 220., 180.][i] };
                        CssOpacity::with_easing(current.value[i], end[i], duration, i == 1 || i == 2, previous)
                    });
                    // Vue removes the nested transition when the overlay's opacity finishes.
                    Flight { start: now, duration: curves[0].duration, curve: FlightCurve::About(curves) }
                } else if css_fade {
                    let previous = self.flight.as_ref().and_then(|f| match &f.curve {
                        FlightCurve::CssOpacity(curve) => Some((curve, now.duration_since(f.start).as_secs_f32() * 1000.)),
                        _ => None,
                    });
                    let curve = CssOpacity::new(current.value[0], end[0], ms, previous);
                    Flight { start: now, duration: curve.duration, curve: FlightCurve::CssOpacity(curve) }
                } else {
                    Flight { start: now, duration: ms, curve: FlightCurve::Surface(Trajectory::new(current, end, ms)) }
                }
            });
        } else if mode != self.mode {
            self.flight = None;
        }
        self.mode = mode;
        if let Some(f) = &self.flight {
            let elapsed = now.duration_since(f.start).as_secs_f32() * 1000.;
            if elapsed < f.duration {
                self.pose = f.curve.sample(elapsed).value;
                self.pose[0] = self.pose[0].clamp(0., 1.);
                w.request_animation_frame();
            } else {
                self.flight = None;
            }
        }
        if self.flight.is_none() {
            if self.visible {
                self.pose = [1., 1., 0., 1.];
            } else if self.mounted() {
                self.restore(fallback, w, cx);
            }
        }
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            cx.update_global::<crate::audit::NativeUiAudit,_>(|a,_|{a.values.insert(audit_id.into(),serde_json::json!({
                "id":self.identity,"open":self.visible,"pose":self.pose,"moving":self.flight.is_some(),"shield":self.shield.is_some(),
                "retained":self.snapshot.as_ref().map_or(0,|v|v.len()),"grouped":self.grouped(),
                "duration":self.flight.as_ref().map(|f|f.duration),"elapsed":self.flight.as_ref().map(|f|now.duration_since(f.start).as_secs_f32()*1000.)
            }).to_string());});
        }
    }
    pub fn leaving(&self) -> Option<AnyElement> {
        let snap = self.snapshot.clone()?;
        let pose = self.pose;
        let focus = self.shield.as_ref()?;
        let grouped = self.grouped();
        Some(
            div()
                .id("dialog-motion-closing")
                .absolute()
                .inset_0()
                .occlude()
                .track_focus(focus)
                .on_key_down(|_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, w, _| {
                            let replay = |w: &mut Window| {
                                for (paint, b, panel) in snap.iter() {
                                    let draw = |w: &mut Window| {
                                        w.paint_snapshot_with_opacity(
                                            paint,
                                            Point::default(),
                                            if grouped { if *panel { pose[3] } else { 1. } } else { pose[0] },
                                        )
                                    };
                                    if *panel && (pose[1] != 1. || pose[2] != 0.) {
                                        w.paint_transformed_layer(
                                            b.center(),
                                            pose[1],
                                            point(px(0.), px(pose[2])),
                                            draw,
                                        )
                                    } else {
                                        draw(w)
                                    }
                                }
                            };
                            if grouped {
                                w.paint_opacity_layer(pose[0], replay)
                            } else {
                                replay(w)
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn queue_picker_css_fade_has_no_scale_and_shortens_reversals() {
        let enter=CssOpacity::new(0.,1.,180.,None);
        assert_eq!(enter.sample(0.),0.);
        assert_eq!(enter.sample(180.),1.);
        let middle=enter.sample(60.);
        let leave=CssOpacity::new(middle,0.,180.,Some((&enter,60.)));
        assert_eq!(leave.sample(0.),middle);
        assert!((leave.duration-180.*middle).abs()<0.001);
        assert_eq!(leave.sample(leave.duration),0.);
        let returning=CssOpacity::new(leave.sample(20.),1.,180.,Some((&leave,20.)));
        assert_eq!(returning.sample(0.),leave.sample(20.));
        assert!(returning.duration>0. && returning.duration<180.);
        assert_eq!(returning.sample(returning.duration),1.);
        assert_eq!(FlightCurve::CssOpacity(enter).sample(60.).value[1],1.);
    }

    #[core::prelude::v1::test]
    fn about_dialog_keeps_distinct_overlay_panel_and_transform_timings() {
        let from=[0.,0.98,12.,0.];let to=[1.,1.,0.,1.];
        let curves=std::array::from_fn(|i|CssOpacity::with_easing(from[i],to[i],[200.,220.,220.,180.][i],i==1||i==2,None));
        let motion=FlightCurve::About(curves);
        let start=motion.sample(0.).value;assert_eq!(start,from);
        let mid=motion.sample(90.).value;
        assert!(mid[0]>0.&&mid[0]<1.&&mid[3]>mid[0]);
        assert!(mid[1]>0.98&&mid[1]<1.&&mid[2]>0.&&mid[2]<12.);
        assert_eq!(motion.sample(180.).value[3],1.);
        assert_eq!(motion.sample(200.).value[0],1.);
        assert_eq!(motion.sample(220.).value,to);
    }
}
