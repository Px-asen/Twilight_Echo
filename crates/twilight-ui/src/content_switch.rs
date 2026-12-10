//! A live destination layered over an inert snapshot of the view it replaces.
use crate::surface_motion::{Sample, Trajectory, WindowMotionExt};
use gpui::{prelude::*, *};
use std::{cell::RefCell, panic::Location, rc::Rc, time::Instant};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub detail: Option<String>,
    pub order: Option<usize>,
}
impl Page {
    fn same(&self, b: &Self) -> bool {
        self.id == b.id && self.detail == b.detail
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Up,
    Down,
    Forward,
    Back,
}
impl Direction {
    fn displacement(self, enter: bool) -> [f32; 2] {
        let sign = if enter { 1. } else { -1. };
        let y = if enter { 16. } else { 10. };
        match self {
            Self::Up => [0., -sign * y],
            Self::Down => [0., sign * y],
            Self::Forward => [sign * 20., 0.],
            Self::Back => [-sign * 20., 0.],
        }
    }
}
/// The two views can have different motion and stacking, as in a tool overlay.
pub struct Transition {
    pub direction: Direction,
    pub enter: [f32; 2],
    pub leave: [f32; 2],
    pub enter_ms: Option<f32>,
    pub leave_ms: Option<f32>,
    pub incoming_on_top: bool,
    /// Vue inserts the snapshot in flow before pinning it on streaming pages.
    pub pin_after_source: bool,
    /// A local SongList can replace only its table while retaining its scrollport.
    pub departure_root_removed: bool,
}
impl Transition {
    pub fn standard(direction: Direction) -> Self {
        Self {
            direction,
            enter: direction.displacement(true),
            leave: direction.displacement(false),
            enter_ms: None,
            leave_ms: None,
            incoming_on_top: true,
            pin_after_source: false,
            departure_root_removed: true,
        }
    }
}
#[derive(Clone)]
struct Run {
    path: Trajectory<3>,
    start: Instant,
    duration: f32,
}
impl Run {
    fn new(from: Sample<3>, to: [f32; 3], duration: f32, start: Instant) -> Self {
        Self {
            path: Trajectory::new(from, to, duration),
            start,
            duration,
        }
    }
    fn at(&self, now: Instant) -> (Sample<3>, bool) {
        let ms = now.duration_since(self.start).as_secs_f32() * 1000.;
        (self.path.sample(ms), ms < self.duration)
    }
}
struct Departure {
    image: Option<ScenePaintSnapshot>,
    presentation: Option<DeparturePresentation>,
    presentation_name: &'static str,
    projection: Option<serde_json::Value>,
    bounds: Bounds<Pixels>,
    root_removed: bool,
    origin: Point<Pixels>,
    pin_y: Pixels,
    run: Run,
    page: Page,
}
#[derive(Default)]
struct State {
    signal: Rc<TimingSignal>,
    page: Option<Page>,
    history: u64,
    direction: Option<Direction>,
    timing: Option<u32>,
    incoming_on_top: bool,
    pending_paint: Option<Instant>,
    prepare_ms: f32,
    enter: Option<Run>,
    leave: Option<Departure>,
    marks: Option<(ScenePaintMark, ScenePaintMark)>,
    offset: Point<Pixels>,
    source_height: Pixels,
    source_bounds: Bounds<Pixels>,
    presentation: Option<DeparturePresentation>,
}

/// Optional unmounted layout for a page whose source removes teleported
/// children before taking its departure snapshot. Constructing it is cheap;
/// capture runs once, only when that exact page leaves with motion enabled.
pub struct DeparturePresentation {
    pub name: &'static str,
    pub capture: Box<dyn FnOnce(Bounds<Pixels>, bool, &mut Window, &mut App) -> (ScenePaintSnapshot, Option<serde_json::Value>)>,
}

#[derive(Default)]
struct TimingSignal {
    target: RefCell<String>,
    active: std::cell::Cell<bool>,
}
#[derive(Default)]
struct HostSignals(
    std::collections::HashMap<(WindowId, &'static str), std::rc::Weak<TimingSignal>>,
);
impl Global for HostSignals {}

// A child may ask while its host is painting (and State is exclusively borrowed).
// The signal is updated from the very same entry sample, not an estimated timeout.
pub fn entering(w: &Window, cx: &App, id: &'static str, target: &str) -> bool {
    cx.try_global::<HostSignals>()
        .and_then(|hosts| hosts.0.get(&(w.window_handle().window_id(), id))?.upgrade())
        .is_some_and(|s| s.active.get() && s.target.borrow().as_str() == target)
}

/// Call from one stable owner's render. An asynchronous destination can keep its old
/// identity until its first real body exists, just like Vue's wait-for-enter.
pub fn present(
    id: &'static str,
    page: Page,
    history: (u64, bool),
    mode: u32,
    clip_to_child: bool,
    child: AnyElement,
    choose: impl FnOnce(&Page, &Page, Option<bool>) -> Transition,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    present_with_departure(id, page, history, mode, clip_to_child, child, None, choose, w, cx)
}

/// Existing callers retain their complete last-frame snapshot by default.
pub fn present_with_departure(
    id: &'static str,
    page: Page,
    history: (u64, bool),
    mode: u32,
    clip_to_child: bool,
    child: AnyElement,
    presentation: Option<DeparturePresentation>,
    choose: impl FnOnce(&Page, &Page, Option<bool>) -> Transition,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let store = w
        .use_keyed_state(id, cx, |w, cx| {
            let state = State::default();
            let map = cx.default_global::<HostSignals>();
            map.0.retain(|_, signal| signal.strong_count() > 0);
            map.0.insert(
                (w.window_handle().window_id(), id),
                Rc::downgrade(&state.signal),
            );
            Rc::new(RefCell::new(state))
        })
        .read(cx)
        .clone();
    let now = Instant::now();
    let mode = if !w.is_visible() || w.last_input_was_keyboard() {
        0
    } else {
        mode
    };
    let duration = |enter: bool, custom: Option<f32>| -> f32 {
        if mode == 0 {
            return 0.;
        }
        if mode == 120 {
            return 100.;
        }
        if let Some(ms) = custom {
            return ms;
        }
        let k = if enter {
            "--te-motion-page-enter"
        } else {
            "--te-motion-page-exit"
        };
        crate::ActiveThemeState::for_window(w, cx)
            .and_then(|t| t.runtime.css_variables.get(k))
            .and_then(|s| {
                s.strip_suffix("ms")
                    .and_then(|v| v.parse().ok())
                    .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|s| s * 1000.))
            })
            .unwrap_or(if enter { 240. } else { 140. })
    };
    let mut s = store.borrow_mut();
    if s.timing != Some(mode) {
        s.enter = None;
        s.leave = None;
        s.pending_paint = None;
        s.timing = Some(mode)
    }
    if let Some(old) = s.page.clone().filter(|old| !old.same(&page)) {
        let d = choose(&old, &page, (s.history != history.0).then_some(history.1));
        s.direction = Some(d.direction);
        s.incoming_on_top = d.incoming_on_top;
        let enter_ms = duration(true, d.enter_ms);
        let exit_ms = duration(false, d.leave_ms);
        let old_time = s.pending_paint.unwrap_or(now);
        let leaving_from = s
            .enter
            .take()
            .map(|v| v.at(old_time).0)
            .unwrap_or(Sample::rest([0., 0., 1.]));
        let arrival = s
            .leave
            .take()
            .filter(|v| v.page.same(&page))
            .map(|v| v.run.at(old_time).0);
        let outgoing = s.presentation.take();
        let image = (exit_ms > 0.).then(|| s.marks.take().and_then(|(a, b)| w.snapshot_paint(a, b))).flatten();
        if exit_ms > 0. && (image.is_some() || outgoing.is_some()) {
            let [x, y] = if mode == 120 { [0.; 2] } else { d.leave };
            s.leave = Some(Departure {
                image,
                presentation_name: outgoing.as_ref().map_or("snapshot", |v| v.name),
                presentation: outgoing,
                projection: None,
                bounds: s.source_bounds,
                root_removed: d.departure_root_removed,
                origin: s.offset,
                pin_y: if d.pin_after_source {
                    s.source_height
                } else {
                    px(0.)
                },
                run: Run::new(leaving_from, [x, y, 0.], exit_ms, now),
                page: old,
            });
        }
        if enter_ms > 0. {
            let [x, y] = if mode == 120 { [0.; 2] } else { d.enter };
            s.enter = Some(Run::new(
                arrival.unwrap_or(Sample::rest([x, y, 0.])),
                [0., 0., 1.],
                enter_ms,
                now,
            ));
        }
        s.pending_paint = (s.enter.is_some() || s.leave.is_some()).then_some(now);
    }
    s.history = history.0;
    s.presentation = presentation;
    if s.page.as_ref().is_none_or(|p| p.id != page.id) {
        s.signal.target.replace(page.id.clone());
    }
    s.page = Some(page);
    let sample_time = s.pending_paint.unwrap_or(now);
    let (pose, entering) = s
        .enter
        .as_ref()
        .map(|v| v.at(sample_time))
        .unwrap_or((Sample::rest([0., 0., 1.]), false));
    s.signal.active.set(entering);
    if !entering {
        s.enter = None
    }
    let departure = s.leave.as_ref().and_then(|v| {
        let (p, moving) = v.run.at(sample_time);
        moving.then_some(p)
    });
    if departure.is_none() {
        s.leave = None
    }
    if entering || departure.is_some() {
        w.request_animation_frame()
    }
    drop(s);
    Plane {
        id,
        clip_to_child,
        child,
        store,
        pose,
        departure,
    }
    .into_any_element()
}
struct Plane {
    id: &'static str,
    clip_to_child: bool,
    child: AnyElement,
    store: Rc<RefCell<State>>,
    pose: Sample<3>,
    departure: Option<Sample<3>>,
}
fn offset(p: Sample<3>) -> Point<Pixels> {
    point(px(p.value[0]), px(p.value[1]))
}
impl Element for Plane {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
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
        let pending = self.store.borrow_mut().leave.as_mut().and_then(|out|
            out.presentation.take().map(|presentation| (presentation, out.bounds, out.root_removed)));
        if let Some((presentation, bounds, root_removed)) = pending {
            let (image, projection) = (presentation.capture)(bounds, root_removed, w, cx);
            if let Some(out) = &mut self.store.borrow_mut().leave {
                out.image = Some(image);
                out.origin = Point::default();
                out.projection = projection;
            }
        }
        w.with_element_offset(offset(self.pose), |w| self.child.prepaint(w, cx));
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
        let mut s = self.store.borrow_mut();
        w.with_content_mask(
            (self.clip_to_child && (s.enter.is_some() || s.leave.is_some()) && !b.is_empty())
                .then_some(ContentMask { bounds: b }),
            |w| {
                let paint_leave = |w: &mut Window| {
                    if let Some((out, p)) = s.leave.as_ref().zip(self.departure)
                        && let Some(image) = &out.image {
                        w.paint_snapshot_with_opacity(
                            image,
                            offset(p) - out.origin + point(px(0.), out.pin_y),
                            p.value[2],
                        );
                    }
                };
                if s.incoming_on_top {
                    paint_leave(w)
                }
                let (a, z) = w.paint_opacity_layer(self.pose.value[2], |w| {
                    let a = w.scene_paint_mark();
                    self.child.paint(w, cx);
                    (a, w.scene_paint_mark())
                });
                if !s.incoming_on_top {
                    paint_leave(w)
                }
                s.marks = Some((a, z));
                s.offset = offset(self.pose);
                s.source_height = b.size.height;
                s.source_bounds = b;
            },
        );
        // WAAPI activates against the committed destination. A slow first layout
        // must not use up its 240 ms before either panel has appeared.
        if let Some(created) = s.pending_paint.take() {
            let painted = Instant::now();
            s.prepare_ms = painted.duration_since(created).as_secs_f32() * 1000.;
            if let Some(enter) = &mut s.enter {
                enter.start = painted
            }
            if let Some(leave) = &mut s.leave {
                leave.run.start = painted
            }
        }
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            let audit = cx.global_mut::<crate::audit::NativeUiAudit>();
            audit.values.insert(self.id.into(),serde_json::json!({"page":s.page.as_ref().map(|p|p.id.as_str()),"detail":s.page.as_ref().and_then(|p|p.detail.as_deref()),"direction":format!("{:?}",s.direction),"prepareMs":s.prepare_ms,"outPinY":s.leave.as_ref().map(|v|v.pin_y.as_f32()),"in":self.pose.value,"out":self.departure.map(|p|p.value),"moving":s.enter.is_some()||s.leave.is_some()}).to_string());
            if let Some(value) = audit.values.get_mut(self.id) {
                let mut v: serde_json::Value = serde_json::from_str(value).expect("route audit");
                v["outPresentation"] = serde_json::json!(s.leave.as_ref().map(|out| out.presentation_name));
                v["outPage"] = serde_json::json!(s.leave.as_ref().map(|out| &out.page.id));
                v["outDetail"] = serde_json::json!(s.leave.as_ref().and_then(|out| out.page.detail.as_ref()));
                v["outProjection"] = serde_json::json!(s.leave.as_ref().and_then(|out| out.projection.as_ref()));
                *value = v.to_string();
            }
        }
    }
}
