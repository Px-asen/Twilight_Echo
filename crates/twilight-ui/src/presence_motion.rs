use crate::surface_motion::{Sample, Trajectory, WindowMotionExt as _};
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Effect {
    Disclosure,
    Inline,
    Popover,
    Record,
    NetworkForm,
}
#[derive(Clone, Copy)]
pub struct Timing {
    pub tier: u32,
    pub enter: f32,
    pub exit: f32,
    pub reflow_exit: f32,
}
impl Timing {
    pub fn new(tier: u32, effect: Effect, w: &Window, cx: &App) -> Self {
        let tier = if w.is_visible() && (matches!(effect, Effect::Record | Effect::NetworkForm) || !w.last_input_was_keyboard()) {
            tier
        } else {
            0
        };
        if effect == Effect::Record {
            return Self {
                tier,
                enter: match tier {
                    0 => 0.,
                    120 => 120.,
                    _ => 280.,
                },
                exit: if tier == 0 { 0. } else { 120. },
                reflow_exit: if tier > 120 { 280. } else { 0. },
            };
        }
        if effect == Effect::NetworkForm {
            let ms = match tier { 0 => 0., 120 => 120., _ => 160. };
            return Self { tier, enter: ms, exit: ms, reflow_exit: 0. };
        }
        let theme = crate::ActiveThemeState::for_window(w, cx);
        let duration = |name: &str, default: f32| {
            if tier == 0 {
                return 0.;
            }
            if tier == 120 {
                return 100.;
            }
            theme
                .and_then(|t| t.runtime.css_variables.get(name))
                .and_then(|s| {
                    let s = s.trim();
                    s.strip_suffix("ms")
                        .and_then(|v| v.parse().ok())
                        .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|v| v * 1000.))
                })
                .unwrap_or(default)
                .clamp(0., 280.)
        };
        let reflow_exit = duration("--te-motion-surface-exit", 140.);
        Self {
            tier,
            enter: duration("--te-motion-surface-enter", 200.),
            exit: if matches!(effect, Effect::Popover | Effect::Inline) {
                reflow_exit
            } else {
                duration("--te-motion-disclosure-exit", 100.)
            },
            reflow_exit,
        }
    }
}
struct Flight<const N: usize> {
    start: Instant,
    ms: f32,
    path: Trajectory<N>,
    css: Option<(Sample<N>, [f32; N], bool, bool)>,
}
impl<const N: usize> Flight<N> {
    fn new(ms: f32, s: Sample<N>, to: [f32; N]) -> Option<Self> {
        (ms > 0.).then(|| Self {
            start: Instant::now(),
            ms,
            path: Trajectory::new(s, to, ms),
            css: None,
        })
    }
    fn css(ms: f32, s: Sample<N>, to: [f32; N], enter: bool, group: bool) -> Option<Self> {
        let mut f = Self::new(ms, s, to)?;
        f.css = Some((s, to, enter, group));
        Some(f)
    }
    fn sample(&self) -> Sample<N> {
        let ms = self.start.elapsed().as_secs_f32() * 1000.;
        if let Some((s, to, enter, group)) = self.css {
            let value = std::array::from_fn(|i| {
                let alpha = group && i == 0;
                let d = if alpha && enter && self.ms == 280. {
                    220.
                } else {
                    self.ms
                };
                let u = (ms / d).clamp(0., 1.);
                let k = if alpha && self.ms != 120. || alpha && !enter {
                    bezier(u, 0.25, 0.1, 0.25, 1.)
                } else {
                    bezier(u, 0.22, 1., 0.36, 1.)
                };
                s.value[i] + (to[i] - s.value[i]) * k
            });
            Sample::rest(value)
        } else {
            self.path.sample(ms)
        }
    }
    fn done(&self) -> bool {
        self.start.elapsed().as_secs_f32() * 1000. >= self.ms
    }
}
pub(crate) fn bezier(x: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if x == 0. || x == 1. {
        return x;
    }
    let cubic = |t: f32, a: f32, b: f32| {
        3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t
    };
    let (mut l, mut h) = (0., 1.);
    for _ in 0..12 {
        let m = (h + l) * 0.5;
        if cubic(m, x1, x2) < x { l = m } else { h = m }
    }
    cubic((l + h) * 0.5, y1, y2)
}
type Pose = [f32; 3]; // opacity, y, scale
const REST: Pose = [1., 0., 1.];
#[derive(Clone, Copy)]
struct Mark {
    start: ScenePaintMark,
    end: ScenePaintMark,
    b: Bounds<Pixels>,
    dy: f32,
}
#[derive(Default)]
struct State {
    fraction: f32,
    open: Option<bool>,
    tier: u32,
    flight: Option<Flight<3>>,
    mark: Option<Mark>,
    snapshot: Option<ScenePaintSnapshot>,
    trigger: Option<FocusHandle>,
    body_focus: Option<FocusHandle>,
    origin_x: Option<Pixels>,
    trigger_center: Option<Pixels>,
    suppress_restore: bool,
}
#[derive(Clone, Default)]
pub struct Presence(Rc<RefCell<State>>);
impl Presence {
    pub fn popover_origin(&self, x: Option<Pixels>) {
        self.0.borrow_mut().trigger_center = x;
    }
    /// A pointer that closes a non-modal popover from outside keeps its own focus target.
    pub fn close_outside(&self) {
        self.0.borrow_mut().suppress_restore = true;
    }
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.0.borrow().mark.map(|m| m.b)
    }
    pub fn closed() -> Self {
        let p = Self::default();
        p.0.borrow_mut().open = Some(false);
        p
    }
    pub fn mounted(&self) -> bool {
        let s = self.0.borrow();
        s.open == Some(true) || s.snapshot.is_some()
    }
    pub fn keyed(key: &str, w: &mut Window, cx: &mut App) -> Self {
        w.use_keyed_state(format!("surface-presence-{key}"), cx, |_, _| {
            Self::default()
        })
        .read(cx)
        .clone()
    }
    pub fn render(
        &self,
        key: &str,
        body: Option<AnyElement>,
        effect: Effect,
        t: Timing,
        flow: Option<&FlowScope>,
        trigger: Option<&FocusHandle>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let mut s = self.0.borrow_mut();
        let open = body.is_some();
        let collapsed = |enter: bool| {
            if t.tier <= 120 {
                [0., 0., 1.]
            } else {
                match effect {
                    Effect::Disclosure => [0., if enter { 6. } else { 4. }, 1.],
                    Effect::Inline => [0., 0., 1.],
                    Effect::Popover => [0., 0., 0.97],
                    Effect::Record => [0., if enter { -8. } else { 0. }, 1.],
                    Effect::NetworkForm => [0., -4., 1.],
                }
            }
        };
        let changed = s.open.is_some_and(|o| o != open);
        if s.tier != t.tier {
            s.flight = None;
            s.snapshot = None;
        }
        if changed {
            let initial = s
                .flight
                .as_ref()
                .map(|f| f.sample())
                .unwrap_or_else(|| Sample::rest(if open { collapsed(true) } else { REST }));
            if open {
                s.snapshot = None;
                s.trigger = trigger.cloned().or_else(|| w.focused(cx));
                s.suppress_restore = false;
                s.origin_x = s.trigger_center.or(Some(w.mouse_position().x));
                if let Some(flow) = flow {
                    flow.relocate(t.enter, t.tier);
                }
            } else {
                if !s.suppress_restore
                    && s.body_focus
                        .as_ref()
                        .is_some_and(|f| f.contains_focused(w, cx))
                    && let Some(f) = trigger.or(s.trigger.as_ref()).filter(|f| f.is_rendered(w))
                {
                    f.focus(w, cx);
                }
                s.snapshot = s.mark.and_then(|m| w.snapshot_paint(m.start, m.end));
            }
            let ms = if open { t.enter } else { t.exit };
            let target = if open { REST } else { collapsed(false) };
            s.flight = if effect == Effect::Inline {
                // Reverse from the current fraction, not from the previous endpoint.
                let remaining = (initial.value[0] - target[0]).abs();
                Flight::css(ms * remaining, initial, target, open, false)
            } else if matches!(effect, Effect::Record | Effect::NetworkForm) {
                Flight::css(ms, initial, target, open, effect == Effect::Record)
            } else {
                Flight::new(ms, initial, target)
            };
        }
        s.tier = t.tier;
        s.open = Some(open);
        if s.flight.as_ref().is_some_and(|f| f.done()) {
            s.flight = None;
        }
        if !open && (s.flight.is_none() || s.snapshot.is_none()) {
            if s.mark.take().is_some()
                && let Some(flow) = flow
            {
                flow.relocate(t.reflow_exit, t.tier);
            }
            s.snapshot = None;
            s.flight = None;
            return None;
        }
        if s.flight.is_some() {
            w.request_animation_frame();
        }
        let pose = s.flight.as_ref().map_or(REST, |f| f.sample().value);
        s.fraction = pose[0].clamp(0., 1.);
        let focus = s
            .body_focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(false))
            .clone();
        let child = if let Some(body) = body {
            div()
                .id(format!("surface-body-focus-{key}"))
                .track_focus(&focus)
                .w_full()
                .when(effect == Effect::Inline, |d| d.flex_shrink_0())
                .child(body)
                .into_any_element()
        } else {
            let b = s.mark?.b;
            // Only the drawing and its occupied flow space survive a leave, never an input target.
            div()
                .w(b.size.width)
                .h(b.size.height)
                .flex_none()
                .into_any_element()
        };
        Some(
            Surface {
                key: key.into(),
                state: self.clone(),
                live: open,
                child,
                effect,
                pose,
            }
            .into_any_element(),
        )
    }
}
/// Keep the body at its natural height and clip only the visible fraction. Siblings,
/// hit targets and the header's chevron all follow the same moving edge.
/// `gap` is the parent column's gap, removed gradually with the last row.
pub fn inline_disclosure(
    key: &str,
    body: Option<AnyElement>,
    tier: u32,
    gap: f32,
    w: &mut Window,
    cx: &mut App,
) -> (f32, Option<AnyElement>) {
    let presence = Presence::keyed(key, w, cx);
    let timing = Timing::new(tier, Effect::Inline, w, cx);
    let open = body.is_some();
    let Some(surface) = presence.render(key, body, Effect::Inline, timing, None, None, w, cx) else {
        return (0., None);
    };
    let state = presence.0.borrow();
    let mut slot = div().w_full().flex_none().flex().flex_col().child(surface);
    if timing.tier <= 120 || state.flight.is_none() {
        return (if open { 1. } else { 0. }, Some(slot.into_any_element()));
    }
    let fraction = state.fraction;
    // On first open the clip is shut. Surface::paint records the unconstrained
    // child height, including theme overrides and wrapped labels, for the next frame.
    let height = state.mark.map_or(px(0.), |mark| mark.b.size.height);
    slot = slot.overflow_hidden().h(height * fraction).mt(px(gap * (fraction - 1.)));
    (fraction, Some(slot.into_any_element()))
}

// PrimeIcons chevron-down, resources/font/PrimeIcons-LICENSE.
const DISCLOSURE_CHEVRON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M512 185.734c-0.084 0-0.183 0-0.282 0-16.621 0-31.655 6.79-42.481 17.748l-403.49 403.49c-6.608 9.557-10.557 21.395-10.557 34.153 0 33.426 27.098 60.522 60.522 60.522 13.37 0 25.728-4.335 35.742-11.677l-0.17 0.119 360.715-358.295 360.715 358.295c9.294 6.106 20.686 9.741 32.927 9.741 33.426 0 60.522-27.098 60.522-60.522 0-11.002-2.935-21.318-8.065-30.207l0.155 0.294-403.485-403.485c-10.561-11.928-25.717-19.583-42.668-20.171l-0.102-0.002z"/></svg>"#;

/// Tree headers turn from right to down; detail buttons turn from down to up.
pub fn disclosure_chevron(fraction: f32, size: Pixels, color: Hsla, tree: bool) -> impl IntoElement {
    let angle = if tree { (fraction - 1.) * std::f32::consts::FRAC_PI_2 } else { fraction * std::f32::consts::PI };
    svg().data(DISCLOSURE_CHEVRON).size(size).flex_shrink_0().text_color(color)
        .with_transformation(Transformation::rotate(radians(angle)))
}

struct Surface {
    key: String,
    state: Presence,
    live: bool,
    child: AnyElement,
    effect: Effect,
    pose: Pose,
}
impl Element for Surface {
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
        if self.live {
            w.with_element_offset(point(px(0.), px(self.pose[1])), |w| {
                self.child.prepaint(w, cx)
            });
        }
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
        let [alpha, dy, scale] = self.pose;
        let mut s = self.state.0.borrow_mut();
        let origin = point(
            s.origin_x.unwrap_or(b.right()).clamp(
                b.left() + px(16.).min(b.size.width / 2.),
                b.right() - px(16.).min(b.size.width / 2.),
            ),
            b.top(),
        );
        let mut draw = |w: &mut Window| {
            if self.live {
                let start = w.scene_paint_mark();
                self.child.paint(w, cx);
                s.mark = Some(Mark {
                    start,
                    end: w.scene_paint_mark(),
                    b,
                    dy,
                });
            } else if let (Some(p), Some(m)) = (&s.snapshot, s.mark) {
                w.paint_snapshot_with_opacity(
                    p,
                    b.origin - m.b.origin + point(px(0.), px(dy - m.dy)),
                    1.,
                );
            }
        };
        w.paint_opacity_layer(alpha.clamp(0., 1.), |w| {
            if self.effect == Effect::Popover && scale != 1. {
                w.paint_transformed_layer(origin, scale, Point::default(), draw)
            } else {
                draw(w)
            }
        });
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            let id = format!("surface-motion-{}", self.key);
            crate::audit::record(id.clone(), vec![b], cx);
            cx.update_global::<crate::audit::NativeUiAudit,_>(|a,_|{a.values.insert(id,serde_json::json!({"frame":w.layout_pass(),"pose":self.pose,"live":self.live,"y":b.top().as_f32(),"h":b.size.height.as_f32()}).to_string());});
        }
    }
}

#[derive(Default)]
struct FlowState {
    epoch: u64,
    css: bool,
    ms: f32,
    ancestor: Option<Point<Pixels>>,
    nodes: BTreeMap<String, Node>,
}
#[derive(Default)]
struct Node {
    last: Option<Point<Pixels>>,
    epoch: u64,
    flight: Option<Flight<2>>,
}
/// Coordinates are relative to the nearest tracked ancestor. Descendants of a
/// moving row therefore neither double its motion nor mistake scrolling for layout.
#[derive(Clone, Default)]
pub struct FlowScope(Rc<RefCell<FlowState>>);
impl FlowScope {
    pub fn relocate_records(&self, ms: f32, tier: u32) {
        self.relocate(ms, tier);
        self.0.borrow_mut().css = true;
    }
    fn relocate(&self, ms: f32, tier: u32) {
        let mut s = self.0.borrow_mut();
        s.epoch += 1;
        s.ms = if tier > 120 { ms } else { 0. };
    }
    pub fn key(key: &str, w: &mut Window, cx: &mut App) -> Self {
        w.use_keyed_state(format!("settings-flow-{key}"), cx, |_, _| Self::default())
            .read(cx)
            .clone()
    }
    pub fn wrap(&self, key: &str, child: impl IntoElement) -> AnyElement {
        Branch {
            key: key.into(),
            scope: self.clone(),
            child: child.into_any_element(),
        }
        .into_any_element()
    }
}
struct Branch {
    key: String,
    scope: FlowScope,
    child: AnyElement,
}
impl Element for Branch {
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
        b: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let normal = b.origin - w.element_offset();
        let (offset, parent) = {
            let mut st = self.scope.0.borrow_mut();
            let parent = st.ancestor.replace(normal);
            let local = normal - parent.unwrap_or_default();
            let epoch = st.epoch;
            let ms = st.ms;
            let css = st.css;
            let n = st.nodes.entry(self.key.clone()).or_default();
            if n.flight.as_ref().is_some_and(|f| f.done()) {
                n.flight = None;
            }
            if epoch != n.epoch {
                let delta = n.last.map(|p| p - local).unwrap_or_default();
                if ms == 0. {
                    n.flight = None;
                } else if delta.x.abs().max(delta.y.abs()) >= px(0.5) {
                    let mut s = n
                        .flight
                        .as_ref()
                        .map_or_else(|| Sample::rest([0., 0.]), |f| f.sample());
                    s.value[0] += delta.x.as_f32();
                    s.value[1] += delta.y.as_f32();
                    n.flight = if css {
                        Flight::css(ms, s, [0., 0.], true, false)
                    } else {
                        Flight::new(ms, s, [0., 0.])
                    };
                }
            }
            n.last = Some(local);
            n.epoch = epoch;
            let v = n
                .flight
                .as_ref()
                .map(|f| f.sample().value)
                .unwrap_or([0., 0.]);
            if n.flight.is_some() {
                w.request_animation_frame();
            }
            (point(px(v[0]), px(v[1])), parent)
        };
        w.with_element_offset(offset, |w| self.child.prepaint(w, cx));
        self.scope.0.borrow_mut().ancestor = parent;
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
        self.child.paint(w, cx);
    }
}
#[derive(IntoElement)]
pub struct DisclosureSlot {
    pub key: &'static str,
    pub body: Option<AnyElement>,
    pub tier: u32,
    pub scope: FlowScope,
}
impl RenderOnce for DisclosureSlot {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Presence::keyed(self.key, w, cx);
        let timing = Timing::new(self.tier, Effect::Disclosure, w, cx);
        p.render(
            self.key,
            self.body,
            Effect::Disclosure,
            timing,
            Some(&self.scope),
            None,
            w,
            cx,
        )
        .unwrap_or_else(|| div().hidden().into_any_element())
    }
}
