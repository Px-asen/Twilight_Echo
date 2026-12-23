//! The main player owns a single travelling cover. Endpoints retain layout,
//! hit-testing and focus while the overlay paints their shared pixels.
use crate::surface_motion::{Sample, Trajectory, WindowMotionExt as _};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::Location,
    rc::{Rc, Weak},
    sync::Arc,
    time::Instant,
};

type Marks = (ScenePaintMark, ScenePaintMark);
type Link = Rc<RefCell<Motion>>;
#[derive(Default)]
struct Owners(HashMap<WindowId, Weak<RefCell<Motion>>>);
impl Global for Owners {}
fn owner(w: &Window, cx: &App) -> Option<Link> {
    cx.try_global::<Owners>()?
        .0
        .get(&w.window_handle().window_id())?
        .upgrade()
}
#[derive(Clone)]
struct Anchor {
    rect: Bounds<Pixels>,
    radius: f32,
    url: String,
    pass: u64,
}
struct Tween<const N: usize> {
    clock: Instant,
    ms: f32,
    path: Trajectory<N>,
}
impl<const N: usize> Tween<N> {
    fn new(from: Sample<N>, to: [f32; N], ms: f32, now: Instant) -> Self {
        Self {
            clock: now,
            ms,
            path: Trajectory::new(from, to, ms),
        }
    }
    fn at(&self, now: Instant) -> Sample<N> {
        self.path
            .sample(now.saturating_duration_since(self.clock).as_secs_f32() * 1000.)
    }
    fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.clock).as_secs_f32() * 1000. >= self.ms
    }
}
struct Flight {
    tween: Tween<4>,
    data: Arc<RenderImage>,
    url: String,
    size: f32,
    radius: f32,
}
struct Fade {
    tween: Tween<1>,
    back: Option<ScenePaintSnapshot>,
}
struct Pending {
    from: Option<Anchor>,
    page: Option<Marks>,
    hero: Option<Marks>,
    alpha: Sample<1>,
}
#[derive(Default)]
struct Motion {
    open: Option<bool>,
    enabled: bool,
    mode: u32,
    viewport: Option<Size<Pixels>>,
    endpoints: [Option<Anchor>; 2],
    page_marks: Option<Marks>,
    hero_marks: Option<Marks>,
    pending: Option<Pending>,
    flight: Option<Flight>,
    fade: Option<Fade>,
    now: Option<Instant>,
    page_ms: [f32; 2],
    cover_ms: f32,
}
fn vec4(b: Bounds<Pixels>) -> [f32; 4] {
    [
        b.origin.x.as_f32(),
        b.origin.y.as_f32(),
        b.size.width.as_f32(),
        b.size.height.as_f32(),
    ]
}
fn bounds([x, y, w, h]: [f32; 4]) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))))
}
fn token(s: Option<&String>, default: f32) -> f32 {
    s.and_then(|v| {
        let v = v.trim();
        v.strip_suffix("ms")
            .and_then(|n| n.parse::<f32>().ok())
            .or_else(|| v.strip_suffix('s')?.parse::<f32>().ok().map(|n| n * 1000.))
    })
    .filter(|v| v.is_finite() && *v >= 0.)
    .unwrap_or(default)
}

impl Motion {
    fn cancel(&mut self) {
        self.flight = None;
        self.fade = None;
        self.pending = None;
    }
    fn begin(&mut self, open: bool, mode: u32, enabled: bool, w: &Window) {
        let now = Instant::now();
        if !enabled || mode == 0 || !self.enabled || self.viewport != Some(w.viewport_size()) {
            self.cancel();
            self.open = Some(open);
        } else if self.mode != mode {
            // Interrupt an existing effect on policy changes, but a *new* route
            // action in this same frame still uses the newly resolved policy.
            self.cancel();
        }
        self.now = Some(now);
        self.enabled = enabled;
        self.viewport = Some(w.viewport_size());
        self.mode = mode;
        if self.open.is_some_and(|old| old != open) && mode != 0 {
            let alpha = self
                .fade
                .as_ref()
                .map(|f| f.tween.at(now))
                .unwrap_or_else(|| Sample::rest([if open { 0. } else { 1. }]));
            self.pending = Some(Pending {
                from: self.endpoints[if open { 0 } else { 1 }].clone(),
                page: self.page_marks,
                hero: self.hero_marks,
                alpha,
            });
            self.fade = None;
        }
        self.open = Some(open);
    }
    fn prepare(&mut self, w: &mut Window, cx: &mut App) {
        let now = Instant::now();
        self.now = Some(now);
        let open = self.open == Some(true);
        if let Some(pending) = self.pending.take() {
            let dest = self.endpoints[if open { 1 } else { 0 }]
                .as_ref()
                .filter(|a| a.pass == w.layout_pass());
            // Opening needs the current bar as well as its captured origin; closing
            // takes the large source from the last interactive playing frame.
            let bar_present = self.endpoints[0]
                .as_ref()
                .is_some_and(|a| a.pass == w.layout_pass());
            let prior = self.flight.take();
            let ms = if open { self.cover_ms } else { 260. };
            self.flight = (|| {
                if self.mode <= 120 || !bar_present || ms <= 0. {
                    return None;
                }
                let a = pending.from.as_ref()?;
                let b = dest?;
                if a.url != b.url || a.url.is_empty() {
                    return None;
                }
                let (from, data, layer_size, radius) =
                    if let Some(f) = prior.filter(|f| f.url == a.url) {
                        (f.tween.at(now), f.data, f.size, f.radius)
                    } else {
                        let decoded = crate::resolve_image_source(&a.url)
                            .use_data(None, w, cx)?
                            .ok()?;
                        if decoded.size(0).width.0 <= 0 || decoded.size(0).height.0 <= 0 {
                            return None;
                        }
                        let v = vec4(a.rect);
                        let t = vec4(b.rect);
                        (
                            Sample::rest(v),
                            decoded,
                            v[2].max(v[3]).max(t[2]).max(t[3]),
                            b.radius,
                        )
                    };
                Some(Flight {
                    tween: Tween::new(from, vec4(b.rect), ms, now),
                    data,
                    url: a.url.clone(),
                    size: layer_size,
                    radius,
                })
            })();
            let ms = if self.mode <= 120 {
                100.
            } else {
                self.page_ms[if open { 0 } else { 1 }]
            };
            let back = pending.page.and_then(|(a, b)| {
                w.snapshot_paint_excluding(
                    a,
                    b,
                    if !open && self.flight.is_some() {
                        pending.hero
                    } else {
                        None
                    },
                )
            });
            self.fade = (ms > 0.).then(|| Fade {
                tween: Tween::new(pending.alpha, [if open { 1. } else { 0. }], ms, now),
                back,
            });
        }
        if self.flight.as_ref().is_some_and(|f| {
            f.tween.done(now)
                || self.endpoints[0]
                    .as_ref()
                    .is_none_or(|a| a.pass != w.layout_pass() || a.url != f.url)
                || open
                    && self.endpoints[1]
                        .as_ref()
                        .is_none_or(|a| a.pass != w.layout_pass() || a.url != f.url)
        }) {
            self.flight = None;
        }
        if self.fade.as_ref().is_some_and(|f| f.tween.done(now)) {
            self.fade = None;
        }
        for anchor in &mut self.endpoints {
            if anchor.as_ref().is_some_and(|a| a.pass != w.layout_pass()) {
                *anchor = None;
            }
        }
        if self.fade.is_some() || self.flight.is_some() {
            w.request_animation_frame();
        }
    }
    fn alpha(&self) -> f32 {
        self.fade
            .as_ref()
            .map_or(if self.open == Some(true) { 1. } else { 0. }, |f| {
                f.tween.at(self.now.unwrap()).value[0].clamp(0., 1.)
            })
    }
}

pub struct Overlay(Link);
/// Call before composing the desktop shell; isolated previews have no owner.
pub fn begin(
    open: bool,
    bar_motion_ms: u32,
    enabled: bool,
    w: &mut Window,
    cx: &mut App,
) -> Overlay {
    let state = w
        .use_keyed_state("playing-page-motion-owner", cx, |_, _| Link::default())
        .read(cx)
        .clone();
    let window_id = w.window_handle().window_id();
    if cx.try_global::<Owners>().is_none() {
        cx.set_global(Owners::default());
    }
    let owners = &mut cx.global_mut::<Owners>().0;
    if !owners.contains_key(&window_id) {
        owners.retain(|_, v| v.strong_count() > 0);
    }
    owners.insert(window_id, Rc::downgrade(&state));
    let mut m = state.borrow_mut();
    let mode = if !w.is_visible() || w.last_input_was_keyboard() {
        0
    } else {
        bar_motion_ms
    };
    if let Some(theme) = crate::ActiveThemeState::for_window(w, cx) {
        let vars = &theme.runtime.css_variables;
        m.page_ms = [
            token(vars.get("--te-motion-page-enter"), 240.),
            token(vars.get("--te-motion-page-exit"), 140.),
        ];
        m.cover_ms = token(vars.get("--te-motion-artwork"), 360.);
    } else {
        m.page_ms = [240., 140.];
        m.cover_ms = 360.;
    }
    m.begin(open, mode, enabled, w);
    drop(m);
    Overlay(state)
}
impl Overlay {
    pub fn painter(self) -> impl IntoElement {
        let st = self.0;
        canvas({let st=st.clone();move|_,w,cx|st.borrow_mut().prepare(w,cx)},move|_,_,w,cx|{
            let m=st.borrow();
            let pose=m.flight.as_ref().map(|f| {
                let rect=bounds(f.tween.at(m.now.unwrap()).value);
                let clipped=ObjectFit::Cover.get_bounds(rect,f.data.size(0));
                let _=w.paint_image_subpixel(rect,clipped,px(f.radius*rect.size.width.as_f32()/f.size).into(),f.data.clone(),0,false);
                rect
            });
            if cx.try_global::<crate::audit::NativeUiAudit>().is_some(){
                crate::audit::record("shared-artwork-flight".into(),pose.into_iter().collect(),cx);
                let v=serde_json::json!({"open":m.open,"alpha":m.alpha(),"movingPage":m.fade.is_some(),"flight":pose.map(vec4),"small":m.endpoints[0].as_ref().filter(|a|a.pass==w.layout_pass()).map(|a|vec4(a.rect)),"large":m.endpoints[1].as_ref().filter(|a|a.pass==w.layout_pass()).map(|a|vec4(a.rect))});
                cx.global_mut::<crate::audit::NativeUiAudit>().values.insert("shared-artwork".into(),v.to_string());
            }
        }).absolute().inset_0()
    }
}

enum Part {
    Route,
    Cover(usize, Option<String>, f32),
}
struct Surface {
    inner: AnyElement,
    part: Part,
}
pub fn route(child: impl IntoElement) -> AnyElement {
    Surface {
        inner: child.into_any_element(),
        part: Part::Route,
    }
    .into_any_element()
}
pub fn cover(child: impl IntoElement, large: bool, url: Option<String>, radius: f32) -> AnyElement {
    Surface {
        inner: child.into_any_element(),
        part: Part::Cover(large as usize, url, radius),
    }
    .into_any_element()
}
impl Element for Surface {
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
        if let Part::Cover(_, Some(url), _) = &self.part {
            crate::cover_sampling::keep_playback_cover(url, cx);
        }
        (self.inner.request_layout(w, cx), ())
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
        if let Part::Cover(ix, url, r) = &self.part
            && let Some(st) = owner(w, cx)
        {
            let visible = b.size.width > px(0.)
                && b.size.height > px(0.)
                && Bounds::new(Point::default(), w.viewport_size()).intersects(&b)
                && w.content_mask().bounds.intersects(&b);
            st.borrow_mut().endpoints[*ix] = url.as_ref().filter(|_| visible).map(|url| Anchor {
                url: url.clone(),
                rect: b,
                radius: *r,
                pass: w.layout_pass(),
            });
        }
        self.inner.prepaint(w, cx);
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
        let Some(st) = owner(w, cx) else {
            return self.inner.paint(w, cx);
        };
        if !st.borrow().enabled {
            return self.inner.paint(w, cx);
        }
        match &self.part {
            Part::Cover(ix, url, _) => {
                let hide = st
                    .borrow()
                    .flight
                    .as_ref()
                    .is_some_and(|f| url.as_deref() == Some(f.url.as_str()));
                let first = w.scene_paint_mark();
                // Only the decoration is wrapped. Its button lives outside this
                // painter, so reversals keep working without a transparent GPU pass.
                if !hide {
                    self.inner.paint(w, cx);
                }
                if *ix == 1 {
                    st.borrow_mut().hero_marks = Some((first, w.scene_paint_mark()));
                }
            }
            Part::Route => {
                let (open, a) = {
                    let m = st.borrow();
                    (m.open == Some(true), m.alpha())
                };
                if open && let Some(back) = st.borrow().fade.as_ref().and_then(|f| f.back.as_ref())
                {
                    w.paint_snapshot(back, Point::default());
                }
                // Mark inside the fade group: interrupted leave can use the
                // current alpha (and its velocity) on unattenuated page pixels.
                let mut draw = |w: &mut Window| {
                    let first = w.scene_paint_mark();
                    self.inner.paint(w, cx);
                    (first, w.scene_paint_mark())
                };
                let marks = if open && a < 1. {
                    w.paint_opacity_layer(a, draw)
                } else {
                    draw(w)
                };
                if !open
                    && let Some(f) = st.borrow().fade.as_ref()
                    && let Some(back) = f.back.as_ref()
                {
                    w.paint_snapshot_with_opacity(back, Point::default(), a);
                }
                let mut m = st.borrow_mut();
                m.page_marks = Some(marks);
            }
        }
    }
}
