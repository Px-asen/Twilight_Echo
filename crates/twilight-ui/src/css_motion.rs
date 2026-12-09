//! Paint-only CSS animation for decorative nodes. Interactive owners keep their
//! own hitboxes; animation never silently moves a control away from its input.
use crate::surface_motion::WindowMotionExt as _;
use gpui::{prelude::*, *};
use std::{cell::RefCell, panic::Location, rc::Rc, time::Instant};
use twilight_theme::native_style::keyframes::{Effect, Pose, Transform};

struct Clock {
    name: String,
    age: f32,
    last: Instant,
    running: bool,
}
#[derive(Default)]
struct Clocks(Vec<Clock>);
pub struct Frame {
    samples: Vec<(Effect, f32)>,
    viewport: [f32; 2],
    base: Option<Transform>,
}
impl Frame {
    /// For a decoration whose CSS base transform is not painted separately.
    pub fn with_base_transform(mut self, base: Option<Transform>) -> Self {
        self.base = base;
        self
    }
    pub fn sample(&self, size: [f32; 2]) -> Pose {
        let mut pose = Pose {
            transform: self.base.map(|t| t.at(size, self.viewport)),
            opacity: None,
            stroke_offset: None,
        };
        for (e, ms) in &self.samples {
            let p = e.sample(*ms, size, self.viewport);
            if p.transform.is_some() {
                pose.transform = p.transform;
            }
            if p.stroke_offset.is_some() {
                pose.stroke_offset = p.stroke_offset;
            }
            if p.opacity.is_some() {
                pose.opacity = p.opacity;
            }
        }
        pose
    }
    /// Generic layers support translation and uniform scale; custom artwork may
    /// consume the complete angle/axis pose directly in its own shader instead.
    pub fn uniform_layer(&self) -> bool {
        self.base
            .is_none_or(|b| b.angle == 0. && b.scale[0] == b.scale[1] && b.scale[0] >= 0.)
            && self.samples.iter().all(|(e, _)| e.is_uniform_layer())
    }
}
pub fn timeline(
    id: impl Into<ElementId>,
    effects: &[Effect],
    policy: u32,
    w: &mut Window,
    cx: &mut App,
) -> Frame {
    let v = w.viewport_size();
    let mut frame = Frame {
        samples: vec![],
        viewport: [v.width.as_f32(), v.height.as_f32()],
        base: None,
    };
    let store = w
        .use_keyed_state(id, cx, |_, _| Rc::new(RefCell::new(Clocks::default())))
        .read(cx)
        .clone();
    let mut clocks = store.borrow_mut();
    if policy == 0 || policy == 120 || effects.is_empty() {
        clocks.0.clear();
        return frame;
    }
    let now = Instant::now();
    let visible = w.is_visible();
    let mut old = std::mem::take(&mut clocks.0);
    let mut moving = false;
    // CSS matches repeated names from the end of the previous animation list.
    for e in effects.iter().rev().filter(|e| e.has_motion()) {
        let mut clock = old
            .iter()
            .rposition(|c| c.name == e.name)
            .map(|i| old.remove(i))
            .unwrap_or_else(|| Clock {
                name: e.name.clone(),
                age: 0.,
                last: now,
                running: false,
            });
        if clock.running {
            clock.age += now.duration_since(clock.last).as_secs_f32() * 1000.
        }
        clock.last = now;
        clock.running = visible && !e.paused;
        moving |= clock.running && e.active_at(clock.age);
        frame.samples.push((e.clone(), clock.age));
        clocks.0.push(clock)
    }
    clocks.0.reverse();
    frame.samples.reverse();
    if moving {
        w.request_animation_frame()
    }
    frame
}
/// Wrap only non-interactive ink. Use a custom painter for rotation/nonuniform
/// scaling; this element does not approximate those as a centered uniform zoom.
pub fn decoration(child: impl IntoElement, frame: Frame) -> impl IntoElement {
    Leaf {
        child: child.into_any_element(),
        frame,
    }
}
struct Leaf {
    child: AnyElement,
    frame: Frame,
}
impl Element for Leaf {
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
        let p = self
            .frame
            .sample([b.size.width.as_f32(), b.size.height.as_f32()]);
        let transform = if self.frame.uniform_layer() {
            p.transform
        } else {
            None
        };
        let [x, y, z, _, _] = transform.unwrap_or([0., 0., 1., 1., 0.]);
        let alpha = p.opacity.unwrap_or(1.);
        if alpha <= 0. || z <= 0. {
            return;
        }
        let draw = |w: &mut Window| self.child.paint(w, cx);
        if x == 0. && y == 0. && z == 1. {
            w.paint_opacity_layer(alpha, draw);
        } else {
            w.paint_opacity_layer(alpha, |w| {
                w.paint_transformed_layer(b.center(), z, point(px(x), px(y)), draw)
            });
        }
    }
}

/// Apply a pure translation during prepaint so buttons, hover, accessibility and
/// their painted positions move together. This is deliberately not a zoom API.
pub fn translated_target(
    child: impl IntoElement,
    offset: Point<Pixels>,
    alpha: f32,
) -> impl IntoElement {
    Translated {
        child: child.into_any_element(),
        offset,
        alpha,
    }
}
struct Translated {
    child: AnyElement,
    offset: Point<Pixels>,
    alpha: f32,
}
impl Element for Translated {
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
        w.with_element_offset(self.offset, |w| {
            self.child.prepaint(w, cx);
        });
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
        if self.alpha > 0. {
            w.paint_opacity_layer(self.alpha, |w| self.child.paint(w, cx));
        }
    }
}
