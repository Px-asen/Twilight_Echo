use super::NoticeHostItem;
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Instant,
};
use twilight_ui::surface_motion::{Sample, Trajectory, WindowMotionExt as _};

#[derive(Clone, Copy)]
pub(super) struct Timing {
    mode: u32,
    enter: f32,
    exit: f32,
}
impl Timing {
    pub fn read(tier: u32, w: &Window, cx: &App) -> Self {
        let mode = if w.is_visible() && !w.last_input_was_keyboard() {
            tier
        } else {
            0
        };
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx);
        let duration = |name: &str, fallback: f32| {
            if mode == 0 {
                return 0.;
            }
            if mode == 120 {
                return 100.;
            }
            theme
                .and_then(|t| t.runtime.css_variables.get(name))
                .and_then(|s| {
                    let s = s.trim();
                    s.strip_suffix("ms")
                        .and_then(|v| v.parse::<f32>().ok())
                        .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|n| n * 1000.))
                })
                .unwrap_or(fallback)
                .clamp(0., 280.)
        };
        Self {
            mode,
            enter: duration("--te-toast-motion-duration", 240.),
            exit: duration("--te-motion-surface-exit", 140.),
        }
    }
}
struct Flight {
    start: Instant,
    ms: f32,
    trajectory: Trajectory<3>,
}
impl Flight {
    fn new(start: Instant, ms: f32, from: Sample<3>, to: [f32; 3]) -> Option<Self> {
        (ms > 0.).then(|| Self {
            start,
            ms,
            trajectory: Trajectory::new(from, to, ms),
        })
    }
    fn sample(&self, now: Instant) -> Sample<3> {
        self.trajectory
            .sample(now.saturating_duration_since(self.start).as_secs_f32() * 1000.)
    }
    fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000. >= self.ms
    }
}
#[derive(Clone, Copy)]
struct Mark {
    start: ScenePaintMark,
    end: ScenePaintMark,
    offset: [f32; 2],
}
struct Row {
    layout: Option<Bounds<Pixels>>,
    flight: Option<Flight>,
    mark: Option<Mark>,
}
struct Exit {
    paint: ScenePaintSnapshot,
    flight: Flight,
    old_layout: Bounds<Pixels>,
    painted_at: [f32; 2],
    stack_origin: Point<Pixels>,
}
#[derive(Default)]
pub(super) struct Stack {
    pub focused: Option<u64>,
    last: Option<Vec<NoticeHostItem>>,
    mode: u32,
    live: BTreeMap<u64, Row>,
    exits: BTreeMap<u64, Exit>,
    clip: Bounds<Pixels>,
    height: Option<Pixels>,
}
pub(super) type Shared = Rc<RefCell<Stack>>;
const REST: [f32; 3] = [0., 0., 1.];
impl Stack {
    pub fn sync(&mut self, items: &[NoticeHostItem], hidden: bool, t: Timing, w: &Window) -> bool {
        let changed = self.last.as_deref() != Some(items);
        let now = Instant::now();
        let allowed = !hidden && t.mode != 0;
        let new_ids = items.iter().map(|i| i.id).collect::<BTreeSet<_>>();
        let animate_new = allowed && self.last.is_some();
        if !allowed || self.mode != t.mode {
            self.exits.clear();
            for row in self.live.values_mut() {
                row.flight = None;
            }
        }
        self.mode = t.mode;
        self.exits.retain(|_, e| !e.flight.done(now));
        if changed || hidden {
            let removed: Vec<_> = self
                .live
                .keys()
                .copied()
                .filter(|id| !new_ids.contains(id))
                .collect();
            for id in removed {
                let row = self.live.remove(&id).unwrap();
                if allowed
                    && let (Some(b), Some(m)) = (row.layout, row.mark)
                    && let Some(paint) = w.snapshot_paint(m.start, m.end)
                {
                    let mut sample = row
                        .flight
                        .as_ref()
                        .map_or_else(|| Sample::rest(REST), |f| f.sample(now));
                    if t.mode == 120 {
                        sample.value[0] = 0.;
                        sample.value[1] = 0.;
                        sample.velocity[0] = 0.;
                        sample.velocity[1] = 0.;
                    }
                    if let Some(flight) = Flight::new(
                        now,
                        t.exit,
                        sample,
                        [if t.mode == 120 { 0. } else { 16. }, 0., 0.],
                    ) {
                        self.exits.insert(
                            id,
                            Exit {
                                paint,
                                flight,
                                old_layout: b,
                                painted_at: m.offset,
                                stack_origin: self.clip.origin,
                            },
                        );
                    }
                }
            }
            if self.height.is_none() && !self.exits.is_empty() {
                self.height = Some(self.clip.size.height);
            }
            for item in items {
                self.live.entry(item.id).or_insert_with(|| Row {
                    layout: None,
                    mark: None,
                    flight: if animate_new {
                        Flight::new(
                            now,
                            t.enter,
                            Sample::rest([0., if t.mode == 120 { 0. } else { -10. }, 0.]),
                            REST,
                        )
                    } else {
                        None
                    },
                });
            }
            self.last = Some(items.to_vec());
        }
        if self.exits.is_empty() {
            self.height = None;
        } else {
            w.request_animation_frame();
        }
        changed
    }
    pub fn height(&self) -> Option<Pixels> {
        self.height
    }
    pub fn has_exits(&self) -> bool {
        !self.exits.is_empty()
    }
    pub fn surface(state: Shared) -> impl IntoElement {
        canvas(
            |b, _, _| b,
            move |_, b, w, cx| {
                let mut stack = state.borrow_mut();
                stack.clip = b;
                let now = Instant::now();
                for (&id, e) in &stack.exits {
                    let v = e.flight.sample(now).value;
                    let delta = (b.origin - e.stack_origin)
                        + point(px(v[0] - e.painted_at[0]), px(v[1] - e.painted_at[1]));
                    w.paint_snapshot_with_opacity(&e.paint, delta, v[2].clamp(0., 1.));
                    audit(id, false, e.old_layout, v, w, cx);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
fn audit(id: u64, live: bool, b: Bounds<Pixels>, v: [f32; 3], w: &Window, cx: &mut App) {
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_none()
    {
        return;
    }
    let delta = point(px(v[0]), px(v[1]));
    let p = Bounds::new(b.origin + delta, b.size);
    twilight_ui::audit::record(format!("notice-motion-{id}"), vec![p, b], cx);
    cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{a.values.insert(format!("notice-motion-{id}"),serde_json::json!({"live":live,"pose":v,"bounds":[p.left().as_f32(),p.top().as_f32(),p.size.width.as_f32(),p.size.height.as_f32()],"frame":w.layout_pass()}).to_string());});
}
pub(super) struct MovingRow {
    pub child: AnyElement,
    pub id: u64,
    pub stack: Shared,
    pub reflow: bool,
    pub timing: Timing,
}
impl Element for MovingRow {
    type RequestLayoutState = ();
    type PrepaintState = ([f32; 3], bool);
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
        b: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let now = Instant::now();
        let (value, moving) = {
            let mut s = self.stack.borrow_mut();
            let row = s.live.get_mut(&self.id).unwrap();
            if let Some(f) = &row.flight
                && f.done(now)
            {
                row.flight = None;
            }
            if self.reflow
                && self.timing.mode > 120
                && let Some(old) = row.layout
                && (old.origin.x - b.origin.x)
                    .as_f32()
                    .abs()
                    .max((old.origin.y - b.origin.y).as_f32().abs())
                    >= 0.5
            {
                let mut sample = row
                    .flight
                    .as_ref()
                    .map_or_else(|| Sample::rest(REST), |f| f.sample(now));
                sample.value[0] += (old.origin.x - b.origin.x).as_f32();
                sample.value[1] += (old.origin.y - b.origin.y).as_f32();
                row.flight = Flight::new(now, self.timing.enter, sample, REST);
            }
            row.layout = Some(b);
            (
                row.flight.as_ref().map_or(REST, |f| f.sample(now).value),
                row.flight.is_some(),
            )
        };
        let offset = point(px(value[0]), px(value[1]));
        w.with_element_offset(offset, |w| self.child.prepaint(w, cx));
        if moving {
            w.request_animation_frame();
        }
        (value, moving)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        pre: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        let (v, _) = *pre;
        w.paint_opacity_layer(v[2].clamp(0., 1.), |w| {
            let start = w.scene_paint_mark();
            self.child.paint(w, cx);
            self.stack.borrow_mut().live.get_mut(&self.id).unwrap().mark = Some(Mark {
                start,
                end: w.scene_paint_mark(),
                offset: [v[0], v[1]],
            });
        });
        audit(self.id, true, b, v, w, cx);
    }
}
