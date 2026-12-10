//! Visual projection of the navigation draft. Only a completed drop edits the draft.
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::BTreeMap, panic::Location, rc::Rc, time::Instant};
use twilight_ui::surface_motion::{Sample, Trajectory, WindowMotionExt};

type Pose = Sample<2>;
type P = Point<Pixels>;
type Rect = Bounds<Pixels>;
fn xy(p: P) -> [f32; 2] {
    [p.x.as_f32(), p.y.as_f32()]
}
fn pt(v: [f32; 2]) -> P {
    point(px(v[0]), px(v[1]))
}
#[derive(Default)]
struct Slot {
    bounds: Rect,
    marks: Option<(ScenePaintMark, ScenePaintMark)>,
    goal: [f32; 2],
    tween: Option<(Instant, Trajectory<2>, f32)>,
}
impl Slot {
    fn at(&self, t: Instant) -> Pose {
        if let Some((start, path, _)) = &self.tween {
            return path.sample(t.duration_since(*start).as_secs_f32() * 1000.);
        }
        Pose::rest(self.goal)
    }
    fn move_to(&mut self, to: [f32; 2], ms: f32, now: Instant, from: Option<Pose>) {
        if from.is_none() && self.goal == to {
            return;
        }
        let from = from.unwrap_or_else(|| self.at(now));
        self.goal = to;
        self.tween = (ms > 0. && (from.value != to || from.velocity != [0.; 2]))
            .then(|| (now, Trajectory::new(from, to, ms), ms));
    }
}
struct Held {
    id: String,
    from: P,
    pointer: P,
    over: Option<String>,
    image: Option<ScenePaintSnapshot>,
}
#[derive(Default)]
struct State {
    slots: BTreeMap<String, Slot>,
    order: Vec<String>,
    held: Option<Held>,
    // Display the release frame until the host consumes the move action.
    awaiting: bool,
    settle: BTreeMap<String, Pose>,
    full: bool,
    last: Option<Instant>,
    remainder: f32,
    viewport: Size<Pixels>,
}
#[derive(Clone, Default)]
pub(super) struct List(Rc<RefCell<State>>, pub ScrollHandle);
struct Lifetime {
    list: List,
    _focus: Subscription,
    _visible: Subscription,
}
impl List {
    pub fn get(w: &mut Window, cx: &mut App, order: Vec<String>, full: bool) -> Self {
        let this = w
            .use_keyed_state(
                "navigation-reorder-session",
                cx,
                |w, cx: &mut Context<Lifetime>| Lifetime {
                    list: Self::default(),
                    _focus: cx.observe_window_activation(w, |s, w, _| {
                        if !w.is_window_active() {
                            s.list.cancel(w);
                        }
                    }),
                    _visible: cx.observe_window_visibility(w, |s, visible, w, _| {
                        if !visible.is_visible() {
                            s.list.cancel(w);
                        }
                    }),
                },
            )
            .read(cx)
            .list
            .clone();
        let now = Instant::now();
        {
            let mut s = this.0.borrow_mut();
            if s.viewport != w.viewport_size()
                || (s.order != order && (s.held.is_some() || s.awaiting))
            {
                s.finish(now);
            }
            s.full = full && w.is_visible() && !w.last_input_was_keyboard();
            s.viewport = w.viewport_size();
            s.order = order;
            if s.held.is_some() && !s.awaiting {
                let bounds = this.1.bounds();
                let pointer = s.held.as_ref().unwrap().pointer;
                let dt = s
                    .last
                    .map_or(0., |last| now.duration_since(last).as_secs_f32().min(0.032));
                s.last = Some(now);
                let edge = (bounds.size.height.as_f32() / 3.).min(44.);
                if edge > 0. {
                    let y = pointer.y.as_f32();
                    let top = bounds.top().as_f32();
                    let bottom = bounds.bottom().as_f32();
                    let ratio = if y < top + edge {
                        -(top + edge - y) / edge
                    } else if y > bottom - edge {
                        (y - bottom + edge) / edge
                    } else {
                        0.
                    };
                    let delta =
                        ratio.signum() * ratio.abs().min(1.).powi(2) * 720. * dt + s.remainder;
                    s.remainder = if ratio == 0. { 0. } else { delta.fract() };
                    if delta.abs() >= 1. {
                        let mut off = this.1.offset();
                        off.y = (off.y - px(delta.trunc())).clamp(-this.1.max_offset().y, px(0.));
                        this.1.set_offset(off);
                    }
                }
                w.request_animation_frame();
            }
        }
        this
    }
    pub fn begin(&self, id: &str, p: P, w: &mut Window) {
        let mut s = self.0.borrow_mut();
        if s.awaiting {
            return;
        }
        let Some(slot) = s.slots.get(id) else { return };
        let image = slot.marks.and_then(|(a, b)| w.snapshot_paint(a, b));
        s.held = Some(Held {
            id: id.into(),
            from: p,
            pointer: p,
            over: Some(id.into()),
            image,
        });
        s.last = Some(Instant::now());
        s.remainder = 0.;
        w.refresh();
    }
    pub fn cancel(&self, w: &mut Window) -> bool {
        let mut s = self.0.borrow_mut();
        if s.held.is_none() || s.awaiting {
            return false;
        }
        s.finish(Instant::now());
        w.refresh();
        true
    }
    pub fn handle(&self, id: String, child: impl IntoElement) -> AnyElement {
        Handle {
            list: self.clone(),
            id,
            child: child.into_any_element(),
        }
        .into_any_element()
    }
    pub fn row(&self, id: String, child: impl IntoElement, accent: Hsla) -> AnyElement {
        Row {
            list: self.clone(),
            id,
            child: child.into_any_element(),
            accent,
        }
        .into_any_element()
    }
    pub fn overlay(&self, drop: impl Fn(String, String) + 'static) -> impl IntoElement {
        let list = self.clone();
        canvas(|_,_,_|(),move|_,_,w,cx|{
            let bounds=list.1.bounds();
            let mut s=list.0.borrow_mut();if s.held.is_none(){return}
            if !s.awaiting{s.hit(bounds,Instant::now());}
            if let Some(h)=&s.held && let Some(img)=&h.image{
                w.with_content_mask(Some(ContentMask{bounds}),|w|w.paint_snapshot_with_opacity(img,h.pointer-h.from,0.5));
            }
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let h=s.held.as_ref().unwrap();
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("navigation-drag".into(),serde_json::json!({"id":h.id,"over":h.over,"delta":xy(h.pointer-h.from),"scroll":list.1.offset().y.as_f32(),"awaiting":s.awaiting,"layer":h.image.is_some(),"order":s.order,"offsets":s.slots.iter().map(|(id,r)|(id,r.at(Instant::now()).value)).collect::<BTreeMap<_,_>>()}).to_string());
            }
            if s.awaiting{return}std::mem::drop(s);
            let mv=list.clone();
            w.on_mouse_event(move|e:&MouseMoveEvent,phase,w,cx|{if phase.capture() && let Some(h)=&mut mv.0.borrow_mut().held{h.pointer=e.position;w.refresh();cx.stop_propagation();}});
            let up=list.clone();
            w.on_mouse_event(move|e:&MouseUpEvent,phase,w,cx|{
                if !phase.capture()||e.button!=MouseButton::Left{return}
                let mut s=up.0.borrow_mut();if let Some(h)=&mut s.held{h.pointer=e.position}else{return}
                s.hit(up.1.bounds(),Instant::now());
                let h=s.held.as_ref().unwrap();
                if let Some(to)=h.over.clone().filter(|v|v!=&h.id){let from=h.id.clone();s.awaiting=true;drop(from,to);}
                else{s.finish(Instant::now());}
                w.refresh();cx.stop_propagation();
            });
        }).absolute().inset_0()
    }
}
impl State {
    fn finish(&mut self, t: Instant) {
        if self.held.take().is_none() {
            return;
        }
        self.settle = self
            .slots
            .iter()
            .map(|(id, slot)| {
                let mut frame = slot.at(t);
                frame.value = xy(slot.bounds.origin + pt(frame.value));
                (id.clone(), frame)
            })
            .collect();
        self.awaiting = false;
        self.last = None;
        self.remainder = 0.;
    }
    fn hit(&mut self, viewport: Rect, _now: Instant) {
        let p = self.held.as_ref().unwrap().pointer;
        let to = viewport
            .contains(&p)
            .then(|| {
                self.order
                    .iter()
                    .find(|k| self.slots.get(*k).is_some_and(|s| s.bounds.contains(&p)))
                    .cloned()
            })
            .flatten();
        self.held.as_mut().unwrap().over = to;
    }
}
struct Row {
    list: List,
    id: String,
    child: AnyElement,
    accent: Hsla,
}
impl Element for Row {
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
        b: Rect,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        {
            let mut s = self.list.0.borrow_mut();
            let from = s.settle.remove(&self.id);
            let full = s.full;
            let slot = s.slots.entry(self.id.clone()).or_default();
            slot.bounds = b;
            if let Some(mut pose) = from {
                pose.value = xy(pt(pose.value) - b.origin);
                slot.move_to(
                    [0.; 2],
                    if full { 200. } else { 0. },
                    Instant::now(),
                    Some(pose),
                );
            }
        }
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Rect,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let (over, held, pos) = {
            let mut s = self.list.0.borrow_mut();
            let over = s
                .held
                .as_ref()
                .is_some_and(|h| h.over.as_ref() == Some(&self.id));
            let held = s.held.as_ref().is_some_and(|h| h.id == self.id);
            let slot = s.slots.get_mut(&self.id).unwrap();
            let now = Instant::now();
            let pos = pt(slot.at(now).value);
            if let Some((start, _, ms)) = &slot.tween {
                if now.duration_since(*start).as_secs_f32() * 1000. < *ms {
                    w.request_animation_frame()
                } else {
                    slot.tween = None
                }
            }
            (over, held, pos)
        };
        w.paint_transformed_layer(P::default(), 1., pos, |w| {
            w.paint_opacity_layer(if held { 0.5 } else { 1. }, |w| {
                self.child.paint(w, cx);
                if over {
                    w.paint_quad(fill(
                        Bounds::new(b.origin, size(b.size.width, px(2.))),
                        self.accent,
                    ));
                }
            })
        });
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .insert(
                    format!("nav-row-motion:{}", self.id),
                    serde_json::json!({"y":b.top().as_f32(),"dy":pos.y.as_f32(),"dimmed":held})
                        .to_string(),
                );
        }
    }
}

// In NavigationPagesDialog the handle, not the row, owns pointer capture.
// Rows retain their slots until the draft order changes on release.
struct Handle {
    list: List,
    id: String,
    child: AnyElement,
}
impl Element for Handle {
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
        _: Rect,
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
        _: Rect,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        if self
            .list
            .0
            .borrow()
            .held
            .as_ref()
            .is_some_and(|h| h.id == self.id && h.image.is_some())
        {
            return;
        }
        let a = w.scene_paint_mark();
        self.child.paint(w, cx);
        self.list
            .0
            .borrow_mut()
            .slots
            .entry(self.id.clone())
            .or_default()
            .marks = Some((a, w.scene_paint_mark()));
    }
}
