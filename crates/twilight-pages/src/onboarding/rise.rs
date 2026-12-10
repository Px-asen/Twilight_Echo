use super::{Model, Scene};
use gpui::{prelude::*, *};
use std::{cell::{Cell, RefCell}, rc::Rc, time::Instant};
use twilight_gpu_fx::backdrop_blur::BackdropBlurCache;
use twilight_theme::native_style::{
    Element as CssElement, ElementTree, MediaEnvironment, keyframes::Effect,
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Node {
    tag: &'static str,
    classes: String,
    card: bool,
}
#[derive(PartialEq)]
struct Key {
    nodes: Vec<Node>,
    width: u32,
    height: u32,
    dark: bool,
    blur: bool,
    easing: String,
}
struct Slot {
    fx: Option<Effect>,
    cache: BackdropBlurCache,
    order: usize,
}
#[derive(Default)]
struct Live {
    scene: Option<(u64, Scene)>,
    started: Option<Instant>,
    stopped: bool,
    key: Option<Key>,
    slots: Vec<Slot>,
}
#[derive(Clone)]
pub(super) struct Stage {
    nodes: Rc<RefCell<Vec<Node>>>,
    card_outset: Rc<Cell<f32>>,
    live: Rc<RefCell<Live>>,
    full: bool,
    blur: bool,
    dark: bool,
}
impl Stage {
    pub fn new(m: &Model, dark: bool, w: &mut Window, cx: &mut App) -> Self {
        let full = m.live["motionPreference"] != "off"
            && m.live["motionPreference"] != "reduced"
            && !(m.live["motionPreference"] == "system" && m.live["reducedMotion"] == true);
        let live = w
            .use_keyed_state("welcome-child-entry", cx, |_, _| {
                Rc::new(RefCell::new(Live::default()))
            })
            .read(cx)
            .clone();
        {
            let mut s = live.borrow_mut();
            let key = Some((m.session, m.flow.scene));
            if s.scene != key {
                s.scene = key;
                s.started = None;
                s.stopped = !full;
            } else if !full {
                s.stopped = true;
            }
        }
        Self {
            nodes: Default::default(),
            card_outset: Default::default(),
            live,
            full,
            blur: m.live["blurEffect"] != false,
            dark,
        }
    }
    /// Both nested decorations and sibling entrances start on the first live paint of the page.
    pub fn animation_age(&self, w: &Window) -> Option<f32> {
        (self.full && w.is_visible())
            .then(|| {
                self.live
                    .borrow()
                    .started
                    .map(|v| v.elapsed().as_secs_f32() * 1000.)
            })
            .flatten()
    }
    fn add(&self, tag: &'static str, classes: &str, card: bool) -> usize {
        let mut n = self.nodes.borrow_mut();
        let i = n.len();
        n.push(Node {
            tag,
            classes: classes.into(),
            card,
        });
        i
    }
    /// An absolute source decoration with animation:none contributes a DOM
    /// sibling, but it is not a rising box and never consumes a layout row.
    pub fn decoration(&self, class: &'static str) {
        self.add("div", class, false);
    }
    pub fn row(
        &self,
        tag: &'static str,
        classes: &'static str,
        child: impl IntoElement,
    ) -> AnyElement {
        Rising {
            child: child.into_any_element(),
            stage: self.clone(),
            index: self.add(tag, classes, false),
            rest: 1.,
        }
        .into_any_element()
    }
    pub fn include_card_shadows(&self, shadows: &[BoxShadow]) {
        for shadow in shadows.iter().filter(|s| !s.inset) {
            let offset = shadow.offset.x.as_f32().abs().max(shadow.offset.y.as_f32().abs());
            let tail = offset + shadow.spread_radius.as_f32() + 3. * shadow.blur_radius.as_f32();
            self.card_outset.set(self.card_outset.get().max(tail));
        }
    }
    pub fn card(&self, selected: bool, has_selection: bool, child: impl IntoElement) -> AnyElement {
        Rising {
            child: child.into_any_element(),
            stage: self.clone(),
            index: self.add(
                "button",
                if selected {
                    "onb-card is-selected"
                } else {
                    "onb-card"
                },
                true,
            ),
            rest: if has_selection && !selected { 0.55 } else { 1. },
        }
        .into_any_element()
    }
    pub fn resolve(&self, w: &Window, cx: &App) {
        let size = w.viewport_size();
        let theme = cx.global::<twilight_ui::ActiveThemeState>();
        let key = Key {
            nodes: self.nodes.borrow().clone(),
            width: size.width.as_f32().to_bits(),
            height: size.height.as_f32().to_bits(),
            dark: self.dark,
            blur: self.blur,
            easing: theme
                .runtime
                .css_variables
                .get("--te-ease-out-expo")
                .cloned()
                .unwrap_or_default(),
        };
        let mut live = self.live.borrow_mut();
        if live.key.as_ref() == Some(&key) {
            return;
        }
        let mut tree = ElementTree::default();
        let html = tree.push(
            CssElement::new("html", &[])
                .attribute("data-theme", if self.dark { "dark" } else { "pureWhite" }),
            None,
        );
        let body = tree.push(
            CssElement::new("body", if self.blur { &[] } else { &["te-no-blur"] }),
            Some(html),
        );
        let wiz = tree.push(
            CssElement::new("div", &["onboarding-wizard"]).attribute("data-motion", "full"),
            Some(body),
        );
        let viewport = tree.push(CssElement::new("div", &["onb-viewport"]), Some(wiz));
        let section = tree.push(CssElement::new("section", &["onb-stage"]), Some(viewport));
        let mut entries = vec![None; key.nodes.len()];
        let mut cards = None;
        // The controls register during assembly; inner cards can be constructed
        // before their outer row, so attach stage siblings and card siblings separately.
        for is_card in [false, true] {
            let nodes: Vec<_> = key
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.card == is_card)
                .collect();
            let count = nodes.len();
            for (order, (i, node)) in nodes.into_iter().enumerate() {
                let parent = if is_card {
                    cards.expect("onb-card must be inside onb-cards")
                } else {
                    section
                };
                let mut classes = node.classes.split_ascii_whitespace().collect::<Vec<_>>();
                if !is_card
                    && classes.contains(&"onb-cards")
                    && !classes.contains(&"has-selection")
                    && key.nodes.iter().any(|n| {
                        n.card
                            && n.classes
                                .split_ascii_whitespace()
                                .any(|c| c == "is-selected")
                    })
                {
                    classes.push("has-selection");
                }
                let css = CssElement::new(node.tag, &classes).sibling_position(order + 1, count);
                let n = tree.push(css, Some(parent));
                if !is_card && classes.contains(&"onb-cards") {
                    cards = Some(n);
                }
                entries[i] = Some((n, order + 1));
            }
        }
        live.slots = entries
            .into_iter()
            .map(|entry| {
                let (n, order) = entry.unwrap();
                let style = super::sky::SHEET.compute_with_environment(
                    &tree,
                    n,
                    &theme.runtime.css_variables,
                    Some(MediaEnvironment::viewport(
                        size.width.as_f32(),
                        size.height.as_f32(),
                    )),
                );
                Slot {
                    order,
                    fx: style.animations.into_iter().find(|e| e.name == "onb-rise"),
                    cache: Default::default(),
                }
            })
            .collect();
        live.key = Some(key);
    }
}
struct Rising {
    child: AnyElement,
    stage: Stage,
    index: usize,
    rest: f32,
}
#[derive(Clone, Copy)]
struct Draw {
    alpha: f32,
    y: f32,
    scale: f32,
    blur: f32,
    age: f32,
    delay: f32,
    order: usize,
    live: bool,
}
impl Element for Rising {
    type RequestLayoutState = ();
    type PrepaintState = Draw;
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
    ) -> Draw {
        let draw = {
            let mut run = self.stage.live.borrow_mut();
            let now = Instant::now();
            let enabled = self.stage.full && !run.stopped && w.is_visible();
            let age = if enabled {
                let start = *run.started.get_or_insert(now);
                now.saturating_duration_since(start).as_secs_f32() * 1000.
            } else {
                0.
            };
            let slot = &run.slots[self.index];
            let mut v = Draw {
                alpha: if self.rest < 1.
                    && b.contains(&w.mouse_position())
                    && w.content_mask().bounds.contains(&w.mouse_position())
                    && !w.last_input_was_keyboard()
                {
                    0.85
                } else {
                    self.rest
                },
                y: 0.,
                scale: 1.,
                blur: 0.,
                age,
                delay: slot.fx.as_ref().map_or(0., |e| e.delay_ms),
                order: slot.order,
                live: false,
            };
            if run.scene.is_some_and(|(_, sc)| sc == Scene::Usage)
                && self.stage.nodes.borrow()[self.index].card
            {
                let hover = b.contains(&w.mouse_position())
                    && w.content_mask().bounds.contains(&w.mouse_position())
                    && !w.last_input_was_keyboard();
                if self.rest < 1. {
                    v.scale = if hover { 1. } else { 0.985 };
                    v.y = if hover { -4. } else { 0. };
                } else if hover {
                    v.scale = 1.015;
                    v.y = -6.;
                }
            }
            if enabled
                && let Some(fx) = &slot.fx
                && fx.active_at(age)
            {
                let screen = w.viewport_size();
                let p = fx.sample(
                    age,
                    [b.size.width.as_f32(), b.size.height.as_f32()],
                    [screen.width.as_f32(), screen.height.as_f32()],
                );
                let [_, y, scale, _, _] = p.transform.unwrap_or([0., 0., 1., 1., 0.]);
                v.y = y;
                v.scale = scale;
                v.alpha = p.opacity.unwrap_or(self.rest);
                v.blur = if self.stage.blur {
                    fx.blur_at(age).unwrap_or(0.)
                } else {
                    0.
                };
                v.live = true;
                w.request_animation_frame();
            }
            v
        };
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let p = &draw;
            let nodes = self.stage.nodes.borrow();
            let n = &nodes[self.index];
            let kind = if n.card { "card" } else { "row" };
            let key = format!("onb-rise-{kind}-{}", p.order);
            let v = serde_json::json!({"frame":w.layout_pass(),"class":n.classes,"n":p.order,"age":p.age,"delay":p.delay,"active":p.live,"y":p.y,"scale":p.scale,"alpha":p.alpha,"blur":p.blur,"layout":[b.left().as_f32(),b.top().as_f32(),b.size.width.as_f32(),b.size.height.as_f32()]});
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
                a.values.insert(key, v.to_string());
            });
        }
        w.with_element_offset(point(px(0.), px(draw.y)), |w| self.child.prepaint(w, cx));
        draw
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        p: &mut Draw,
        w: &mut Window,
        cx: &mut App,
    ) {
        let cache = self.stage.live.borrow().slots[self.index].cache.clone();
        // Both isolation layers must contain the feathered shadow during entry and hover.
        let nodes = self.stage.nodes.borrow();
        let node = &nodes[self.index];
        let shadow_outset = if node.card || node.classes.split_ascii_whitespace().any(|c| c == "onb-cards") {
            self.stage.card_outset.get()
        } else {
            0.
        };
        drop(nodes);
        super::scene_motion::paint_rise(
            w,
            Bounds::new(b.origin + point(px(0.), px(p.y)), b.size),
            p.scale,
            p.alpha,
            p.blur,
            shadow_outset,
            cache,
            |w| self.child.paint(w, cx),
        );
    }
}
