use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc, time::Instant};
use twilight_ui::surface_motion::{Sample, Trajectory, WindowMotionExt as _};

#[derive(Clone, Copy)]
pub(crate) enum Drawer {
    Volume,
    Queue,
    Hifi,
    Flyout,
    Section { index: usize, backward: bool },
}

impl Drawer {
    fn id(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::Queue => "queue",
            Self::Hifi => "hifi",
            Self::Flyout => "experience",
            Self::Section { index, .. } => [
                "hifi-signal",
                "hifi-output",
                "hifi-dsp",
                "hifi-tools",
                "hifi-lyrics",
            ][index],
        }
    }
    fn displacement(self, entering: bool) -> f32 {
        match (self, entering) {
            (Self::Section { backward, .. }, _) => {
                (if entering { 16. } else { -10. }) * if backward { -1. } else { 1. }
            }
            (Self::Hifi | Self::Flyout, true) => 28.,
            (Self::Hifi | Self::Flyout, false) => 20.,
            (_, true) => 18.,
            (_, false) => 12.,
        }
    }
    fn offset(self, d: f32) -> Point<Pixels> {
        if matches!(self, Self::Hifi | Self::Flyout) {
            point(px(d), px(0.))
        } else {
            point(px(0.), px(d))
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Full,
    Reduced,
    Off,
}

fn milliseconds(value: Option<&String>, default: f32) -> f32 {
    value
        .and_then(|s| {
            let s = s.trim();
            s.strip_suffix("ms")
                .and_then(|n| n.parse::<f32>().ok())
                .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|v| v * 1000.))
        })
        .filter(|ms| ms.is_finite() && *ms >= 0.)
        .unwrap_or(default)
}

#[derive(Default)]
struct State {
    goal: Option<bool>,
    mode: Option<Mode>,
    running: Option<(Instant, Trajectory<2>)>,
    marks: Rc<Cell<Option<(ScenePaintMark, ScenePaintMark, f32)>>>,
    leaving: Option<(Rc<ScenePaintSnapshot>, f32)>,
}

fn timing(kind: Drawer, open: bool, policy_ms: u32, w: &Window, cx: &App) -> (Mode, f32) {
    let mode = if !w.is_visible() || w.last_input_was_keyboard() || policy_ms == 0 {
        Mode::Off
    } else if policy_ms == 120 {
        Mode::Reduced
    } else {
        Mode::Full
    };
    let theme = twilight_ui::ActiveThemeState::for_window(w, cx);

    let duration = match mode {
        Mode::Off => 0.,
        Mode::Reduced => 100.,
        Mode::Full => milliseconds(
            theme.as_ref().and_then(|t| {
                t.runtime
                    .css_variables
                    .get(if matches!(kind, Drawer::Section { .. }) {
                        if open {
                            "--te-motion-page-enter"
                        } else {
                            "--te-motion-page-exit"
                        }
                    } else if open {
                        "--te-motion-panel"
                    } else {
                        "--te-motion-exit"
                    })
            }),
            if matches!(kind, Drawer::Section { .. }) {
                if open { 240. } else { 140. }
            } else if open {
                280.
            } else {
                180.
            },
        ),
    };
    (mode, duration)
}
impl State {
    fn advance(
        &mut self,
        kind: Drawer,
        open: bool,
        mode: Mode,
        duration: f32,
        now: Instant,
        w: &Window,
    ) -> [f32; 2] {
        let s = self;
        let sample_running = |s: &State| {
            s.running
                .as_ref()
                .map(|(start, t)| t.sample(now.duration_since(*start).as_secs_f32() * 1000.))
        };
        let closed = |entering| {
            if mode == Mode::Full {
                kind.displacement(entering)
            } else {
                0.
            }
        };
        let target = if open { [0., 1.] } else { [closed(false), 0.] };
        if s.mode != Some(mode) {
            s.running = None;
            s.leaving = None;
        }
        if s.goal.is_none() || duration <= 0. {
            s.running = None;
            s.leaving = None;
        } else if s.goal != Some(open) {
            let mut start = sample_running(s)
                .filter(|_| !open || !matches!(kind, Drawer::Section { .. }))
                .unwrap_or_else(|| Sample::rest(if open { [closed(true), 0.] } else { [0., 1.] }));
            if !(0. ..=1.).contains(&start.value[1]) {
                start.value[1] = start.value[1].clamp(0., 1.);
                start.velocity[1] = 0.;
            }
            if open {
                s.leaving = None
            } else {
                s.leaving = s
                    .marks
                    .take()
                    .and_then(|(a, b, d)| w.snapshot_paint(a, b).map(|paint| (Rc::new(paint), d)));
            }
            s.running = (open || s.leaving.is_some())
                .then(|| (now, Trajectory::new(start, target, duration)));
        }
        s.goal = Some(open);
        s.mode = Some(mode);
        let pose = sample_running(s)
            .unwrap_or_else(|| Sample::rest(target))
            .value;
        if pose == target {
            s.running = None;
            s.leaving = None;
        }
        pose
    }
}

// One owner per mounted drawer. Live panels keep their real layout and controls;
// exiting panels retain paint only, so there is no second interactive subtree.
#[derive(IntoElement)]
pub(crate) struct DrawerMotion {
    kind: Drawer,
    child: Option<AnyElement>,
    policy_ms: u32,
    obsolete: bool,
}
impl DrawerMotion {
    pub(crate) fn new(kind: Drawer, child: Option<AnyElement>, policy_ms: u32) -> Self {
        Self {
            kind,
            child,
            policy_ms,
            obsolete: false,
        }
    }
}
impl RenderOnce for DrawerMotion {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            kind,
            child,
            policy_ms,
            obsolete,
        } = self;
        let open = child.is_some();
        let (mode, duration) = timing(kind, open, policy_ms, w, cx);
        let state = w.use_keyed_state(format!("{}-drawer-transition", kind.id()), cx, |_, _| {
            State::default()
        });
        let now = Instant::now();
        let (sample, marks, leaving, moving) = state.update(cx, |s, _| {
            if obsolete {
                s.running = None;
                s.leaving = None;
                s.goal = Some(false);
                s.marks.take();
            }
            let pose = s.advance(kind, open, mode, duration, now, w);
            (
                pose,
                s.marks.clone(),
                s.leaving.clone(),
                s.running.is_some(),
            )
        });
        if moving {
            w.request_animation_frame();
        }
        let [distance, alpha] = sample;
        let alpha = alpha.clamp(0., 1.);
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{
                a.values.insert(format!("motion-drawer-{}",kind.id()),serde_json::json!({"open":open,"offset":distance,"opacity":alpha,"moving":moving,"inert":leaving.is_some()}).to_string());
            });
        }
        match child {
            Some(child) => Presented {
                child,
                kind,
                distance,
                alpha,
                marks,
            }
            .into_any_element(),
            None => {
                let ghost = canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        if let Some((paint, last)) = leaving {
                            w.paint_snapshot_with_opacity(
                                &paint,
                                kind.offset(distance - last),
                                alpha,
                            );
                        }
                    },
                );
                ghost.absolute().w(px(0.)).h(px(0.)).into_any_element()
            }
        }
    }
}

struct Presented {
    child: AnyElement,
    kind: Drawer,
    distance: f32,
    alpha: f32,
    marks: Rc<Cell<Option<(ScenePaintMark, ScenePaintMark, f32)>>>,
}
impl Element for Presented {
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
        w.with_element_offset(self.kind.offset(self.distance), |w| {
            self.child.prepaint(w, cx);
        });
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        w.paint_opacity_layer(self.alpha, |w| {
            let first = w.scene_paint_mark();
            self.child.paint(w, cx);
            // MotionTransition pins a deck clone after inserting it immediately
            // before the old in-flow section. Its measured origin is therefore
            // one old section height below the live slot, inside the scrollport.
            let reference = match self.kind {
                Drawer::Section { .. } => self.distance - bounds.size.height.as_f32(),
                _ => self.distance,
            };
            self.marks.set(Some((first, w.scene_paint_mark(), reference)));
        });
    }
}

/// Five keyed page bodies: the header, navigation rail and extension card do not move.
#[derive(IntoElement)]
pub(crate) struct ConsoleSections {
    pub tab: crate::view_model::HifiPanelTab,
    pub body: AnyElement,
    pub policy_ms: u32,
}
impl RenderOnce for ConsoleSections {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::view_model::HifiPanelTab::*;
        let index = match self.tab {
            SignalPath => 0,
            Output => 1,
            Dsp => 2,
            Tools => 3,
            Lyrics => 4,
        };
        let selection = w.use_keyed_state("hifi-section-order", cx, |_, _| {
            (index, None::<usize>, false)
        });
        let (old, backward) = selection.update(cx, |s, _| {
            if s.0 != index {
                *s = (index, Some(s.0), index < s.0);
            }
            (s.1, s.2)
        });
        let mut body = Some(self.body);
        let mut deck = div().relative().w_full();
        for k in (0..5).filter(|k| *k != index).chain([index]) {
            deck = deck.child(DrawerMotion {
                kind: Drawer::Section { index: k, backward },
                child: if k == index { body.take() } else { None },
                policy_ms: self.policy_ms,
                obsolete: k != index && Some(k) != old,
            });
        }
        deck
    }
}

/// Host flyout: the scrim fades at window coordinates and the panel translates;
/// both share exactly one opacity pass. Only immutable paint survives dismissal.
#[derive(Default)]
pub struct ExperienceFlyoutMotion {
    panel: State,
    backdrop_marks: Rc<Cell<Option<(ScenePaintMark, ScenePaintMark, f32)>>>,
    backdrop_snapshot: Option<Rc<ScenePaintSnapshot>>,
    pose: [f32; 2],
    opener: Option<FocusHandle>,
}
impl ExperienceFlyoutMotion {
    pub fn mounted(&self) -> bool {
        self.panel.goal == Some(true) || self.panel.running.is_some()
    }
    pub fn update(&mut self, open: bool, policy_ms: u32, w: &mut Window, cx: &mut App) {
        let (mode, duration) = timing(Drawer::Flyout, open, policy_ms, w, cx);
        let previous = self.panel.goal.unwrap_or(false);
        if self.panel.goal.is_none() {
            self.panel.goal = Some(false);
            self.panel.mode = Some(mode);
        }
        if open && !previous {
            self.opener = w.focused(cx);
            self.backdrop_snapshot = None;
        } else if !open && previous {
            self.backdrop_snapshot = self
                .backdrop_marks
                .take()
                .and_then(|(a, b, _)| w.snapshot_paint(a, b))
                .map(Rc::new);
            // Return control immediately; the departing paint must not take new inputs.
            if let Some(opener) = self.opener.take() {
                opener.focus(w, cx)
            }
        }
        self.pose = self
            .panel
            .advance(Drawer::Flyout, open, mode, duration, Instant::now(), w);
        if self.panel.running.is_some() {
            w.request_animation_frame();
        } else {
            self.backdrop_snapshot = None;
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{a.values.insert("motion-experience-flyout".into(),serde_json::json!({
                "open":open,"offset":self.pose[0],"opacity":self.pose[1].clamp(0.,1.),"moving":self.panel.running.is_some(),"inert":self.panel.leaving.is_some()
            }).to_string());});
        }
    }
    pub fn current(
        &self,
        title: String,
        back: impl IntoElement,
        panel: impl IntoElement,
    ) -> AnyElement {
        let [distance, alpha] = self.pose;
        let layer = |child, offset, marks| {
            Presented {
                child,
                kind: Drawer::Flyout,
                distance: offset,
                alpha: 1.,
                marks,
            }
            .into_any_element()
        };
        let root = div()
            .id("experience-flyout")
            .role(Role::Dialog)
            .aria_label(title)
            .absolute()
            .inset_0()
            .child(layer(
                back.into_any_element(),
                0.,
                self.backdrop_marks.clone(),
            ))
            .child(layer(
                panel.into_any_element(),
                distance,
                self.panel.marks.clone(),
            ));
        Presented {
            child: root.into_any_element(),
            kind: Drawer::Flyout,
            distance: 0.,
            alpha: alpha.clamp(0., 1.),
            marks: Default::default(),
        }
        .into_any_element()
    }
    pub fn departure(&self) -> Option<AnyElement> {
        let (panel, source) = self.panel.leaving.clone()?;
        let shade = self.backdrop_snapshot.clone()?;
        let [distance, alpha] = self.pose;
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, w, _| {
                    w.paint_opacity_layer(alpha.clamp(0., 1.), |w| {
                        w.paint_snapshot(&shade, Point::default());
                        w.paint_snapshot(&panel, point(px(distance - source), px(0.)));
                    })
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}
