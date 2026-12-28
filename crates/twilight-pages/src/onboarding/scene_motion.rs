//! Vue's out-in choreography: the old body exits before the next can receive
//! pointer or keyboard input. Navigation, progress and footer remain live.
use gpui::{prelude::*, *};
use std::{cell::RefCell, panic::Location, rc::Rc, time::Instant};
#[cfg(windows)]
use std::sync::Arc;
use twilight_core::onboarding::Scene;
use twilight_gpu_fx::backdrop_blur::BackdropBlurCache;
#[cfg(windows)]
use twilight_gpu_fx::{
    backdrop_blur::BackdropBlurSurface,
    lyric_viewport_mask::GroupOpacitySurface,
};
use twilight_ui::{ActiveThemeState, CubicBezier, surface_motion::WindowMotionExt};

#[derive(Clone, Copy, Debug)]
struct Pose {
    y: f32,
    scale: f32,
    alpha: f32,
    blur: f32,
}
impl Pose {
    const REST: Self = Self {
        y: 0.,
        scale: 1.,
        alpha: 1.,
        blur: 0.,
    };
}
#[derive(Clone, Copy)]
struct Mark {
    pair: (ScenePaintMark, ScenePaintMark),
    center: Point<Pixels>,
    pose: Pose,
}
struct Leave {
    image: ScenePaintSnapshot,
    mark: Mark,
}
#[derive(Default)]
struct State {
    key: Option<(u64, Scene)>,
    mark: Option<Mark>,
    leave: Option<Leave>,
    start: Option<Instant>,
    sign: f32,
    blur: BackdropBlurCache,
}
fn curve(cx: &App, key: &str, fallback: [f32; 4]) -> CubicBezier {
    ActiveThemeState::global(cx)
        .runtime
        .css_variables
        .get(key)
        .map(|v| twilight_ui::theme_cx::parse_css_easing(v))
        .unwrap_or(CubicBezier {
            x1: fallback[0],
            y1: fallback[1],
            x2: fallback[2],
            y2: fallback[3],
        })
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Still,
    Exit,
    Enter,
}
pub(super) fn present(
    child: AnyElement,
    session: u64,
    scene: Scene,
    back: bool,
    enabled: bool,
    blurred: bool,
    w: &mut Window,
    cx: &mut App,
) -> (AnyElement, bool) {
    let store = w
        .use_keyed_state("welcome-depth", cx, |_, _| {
            Rc::new(RefCell::new(State::default()))
        })
        .read(cx)
        .clone();
    let now = Instant::now();
    let mut s = store.borrow_mut();
    let exit = ActiveThemeState::global(cx)
        .runtime
        .css_variables
        .get("--te-motion-panel")
        .and_then(|s| s.trim().strip_suffix("ms")?.parse().ok())
        .unwrap_or(280.);
    let (enter, out_y, in_y, out_scale, in_scale) = (560f32, -40., 72., 0.955, 0.97);
    let model = (session, scene);
    if !enabled || !w.is_visible() || s.key.is_none_or(|v| v.0 != session) {
        s.leave = None;
        s.start = None;
    } else if s.key != Some(model) {
        // During departure Vue replaces only the pending destination. If the
        // live destination was already on screen, keep its actual current pose.
        if s.leave.is_none() {
            s.leave = s.mark.take().and_then(|m| {
                w.snapshot_paint(m.pair.0, m.pair.1)
                    .map(|image| Leave { image, mark: m })
            });
            s.start = Some(now);
        }
        s.sign = if back { -1. } else { 1. };
    }
    s.key = Some(model);
    let mut pose = Pose::REST;
    let mut phase = Phase::Still;
    let ease = CubicBezier {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.,
    };
    if let Some(start) = s.start {
        let ms = (now - start).as_secs_f32() * 1000.;
        let has_old = s.leave.is_some();
        let elapsed = if has_old { ms - exit } else { ms };
        if has_old && ms < exit {
            phase = Phase::Exit;
            let p = (ms / exit.max(1.)).clamp(0., 1.);
            let t = curve(cx, "--te-ease-enter", [0.22, 1., 0.36, 1.]).sample(p);
            let a = s.leave.as_ref().unwrap().mark.pose;
            pose = Pose {
                y: a.y + (s.sign * out_y - a.y) * t,
                scale: a.scale + (out_scale - a.scale) * t,
                alpha: a.alpha * (1. - ease.sample(p)),
                blur: if blurred {
                    a.blur + (10. - a.blur) * t
                } else {
                    0.
                },
            };
        } else if elapsed < enter {
            phase = Phase::Enter;
            let p = (elapsed / enter.max(1.)).clamp(0., 1.);
            let remain = 1. - curve(cx, "--te-ease-out-expo", [0.16, 1., 0.3, 1.]).sample(p);
            pose = Pose {
                y: s.sign * in_y * remain,
                scale: 1. - (1. - in_scale) * remain,
                alpha: ease.sample(p),
                blur: if blurred { 12. * remain } else { 0. },
            };
            if has_old {
                s.leave = None;
                s.start = Some(now - std::time::Duration::from_secs_f32(elapsed.max(0.) / 1000.));
            }
        } else {
            s.leave = None;
            s.start = None;
        }
    }
    if phase != Phase::Still {
        w.request_animation_frame()
    }
    drop(s);
    (
        Body {
            store,
            child,
            pose,
            phase,
        }
        .into_any_element(),
        phase == Phase::Exit,
    )
}
struct Body {
    store: Rc<RefCell<State>>,
    child: AnyElement,
    pose: Pose,
    phase: Phase,
}
#[cfg(not(windows))]
fn paint_group(w: &mut Window, p: Pose, _: BackdropBlurCache, paint: impl FnOnce(&mut Window)) {
    w.paint_opacity_layer(p.alpha, paint);
}
#[cfg(windows)]
fn paint_group(w: &mut Window, p: Pose, cache: BackdropBlurCache, paint: impl FnOnce(&mut Window)) {
    if p.blur <= 0.04 {
        w.paint_opacity_layer(p.alpha, paint);
        return;
    }
    let clip = w.content_mask().bounds;
    let [begin, end] = GroupOpacitySurface::filtered_pair(p.alpha);
    let blur = BackdropBlurSurface::new(p.blur * w.scale_factor(), cache).clamp_to_bounds(true);
    w.paint_transformed_layer(Point::default(), 1., Point::default(), |w| {
        twilight_ui::paint_gpu_surface(w, clip, Default::default(), begin);
        paint(w);
        twilight_ui::paint_gpu_surface(w, clip, Default::default(), Arc::new(blur));
        twilight_ui::paint_gpu_surface(w, clip, Default::default(), end);
    });
}
/// Paint the staged child's local ink. Its prepaint owns the Y offset so
/// focus and pointer bounds follow the same vertical trajectory.
pub(super) fn paint_rise(
    w: &mut Window,
    bounds: Bounds<Pixels>,
    scale: f32,
    alpha: f32,
    blur: f32,
    shadow_outset: f32,
    cache: BackdropBlurCache,
    draw: impl FnOnce(&mut Window),
) {
    if alpha <= 0. {
        return;
    }
    if alpha == 1. && scale == 1. && blur <= 0.04 {
        draw(w);
        return;
    }
    let clip = w.content_mask().bounds.intersect(
        &bounds.dilate(px(24. + shadow_outset * scale + blur * 3.)),
    );
    if clip.is_empty(){return}
    w.with_content_mask(Some(ContentMask{bounds:clip}),|w|paint_group(w,
        Pose{y:0.,scale,alpha,blur},cache,
        |w|w.paint_transformed_layer(bounds.center(),scale,Point::default(),draw)));
}

impl Element for Body {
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
        if self.phase != Phase::Exit {
            w.with_element_offset(point(px(0.), px(self.pose.y)), |w| {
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
        let p = self.pose;
        let mut s = self.store.borrow_mut();
        let cache = s.blur.clone();
        match self.phase {
            Phase::Exit => {
                if let Some(old) = &s.leave {
                    let m = old.mark;
                    paint_group(w, p, cache, |w| {
                        w.paint_transformed_layer(
                            m.center,
                            p.scale,
                            point(px(0.), px(p.y - m.pose.y)),
                            |w| w.paint_snapshot(&old.image, Point::default()),
                        )
                    });
                }
            }
            _ => {
                let mut marks = None;
                paint_group(w, p, cache, |w| {
                    w.paint_transformed_layer(b.center(), p.scale, Point::default(), |w| {
                        let a = w.scene_paint_mark();
                        self.child.paint(w, cx);
                        marks = Some((a, w.scene_paint_mark()));
                    })
                });
                s.mark = marks.map(|pair| Mark {
                    pair,
                    center: b.center(),
                    pose: p,
                });
            }
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("welcome-depth".into(),serde_json::json!({"phase":format!("{:?}",self.phase),"y":p.y,"scale":p.scale,"alpha":p.alpha,"blur":p.blur,"scene":format!("{:?}",s.key.map(|k|k.1))}).to_string());
        }
    }
}
