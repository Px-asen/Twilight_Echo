//! The Nova sidebar: quiet neutral rows, one soft accent puck that flows between routes with a
//! halftone wake, hairline group lines, and a flat dock. It keeps every route, group, widget and
//! tool of the classic menu, the same focus keys, the same audit ids and the same player-bar
//! clearance.

use crate::echo::*;
use crate::hifi_nova::kit::{Hint, Pal, drive, figure, hei, posed, ring, run, tr};
use crate::metrics::ShellRect;
use crate::shell_grid::resolve_preset_shell_profile;
use crate::side_menu::{
    NovaWidgetInk, SIDE_MENU_OVERLAP_GAP_PX, SideMenuGeometry, SideMenuStyle, SidebarWidgetsState, ToolInk,
    covers_tools, nova_widgets, slot_for_nav_entry,
};
use crate::sidebar_focus::{self, Keys};
use crate::view_model::{NavigationPageEntry, ShellAction, ShellActions, ShellViewModel};
use gpui::{
    AnyElement, App, Bounds, Canvas, Div, Entity, FontWeight, Hsla, Pixels, SharedString, Stateful, Window, canvas,
    div, point, prelude::*, px, size,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    f32::consts::{PI, TAU},
    rc::Rc,
    sync::Arc,
    time::Instant,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::presence_motion::inline_disclosure;

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// ---------------------------------------------------------------------------------------------
// The puck
// ---------------------------------------------------------------------------------------------

/// The leading edge is quick and slightly loose, the trailing edge catches up later, so the puck
/// stretches towards its destination and lands with a small squash.
const LEAD: (f32, f32) = (24., 0.7);
const TRAIL: (f32, f32) = (12.5, 1.);
const SIDE: (f32, f32) = (22., 1.);
const BORN_SECS: f32 = 0.34;

#[derive(Clone, Copy, Default)]
struct Edge {
    v: f32,
    vel: f32,
    t: f32,
}

impl Edge {
    fn snap(&mut self, t: f32) {
        *self = Self { v: t, vel: 0., t };
    }

    fn step(&mut self, dt: f32, (omega, zeta): (f32, f32)) {
        let n = (dt * 240.).ceil().max(1.) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            let acc = -omega * omega * (self.v - self.t) - 2. * zeta * omega * self.vel;
            self.vel += acc * h;
            self.v += self.vel * h;
        }
    }

    fn settled(&self) -> bool {
        (self.v - self.t).abs() < 0.2 && self.vel.abs() < 3.
    }
}

/// The puck's state: top, bottom, left, right and head height, each on its own spring, plus what
/// it covered last frame.
#[derive(Default)]
struct Track {
    page: Option<String>,
    goal: [f32; 5],
    edges: [Edge; 5],
    down: bool,
    delta: [f32; 4],
    last: Option<Instant>,
    born: Option<Instant>,
    /// Absolute bounds of the painted head and of every row, from the last frame.
    head: Option<Bounds<Pixels>>,
    rows: HashMap<String, Bounds<Pixels>>,
}

struct Shape {
    head: [f32; 4],
    tail: Option<(f32, f32)>,
    born: f32,
    dest: [f32; 4],
}

impl Track {
    /// Collapsing unmounts the children at once; keep the selected child's offset so the puck can
    /// slide back into its header with the disclosure.
    fn group_target(&mut self, page: &str, header: [f32; 4], child: Option<[f32; 4]>, f: f32) -> [f32; 4] {
        if let Some(c) = child {
            self.delta = std::array::from_fn(|i| c[i] - header[i]);
        } else if self.page.as_deref() != Some(page) {
            self.delta = [0.; 4];
        }
        std::array::from_fn(|i| header[i] + self.delta[i] * f)
    }

    fn forget(&mut self) {
        self.page = None;
        self.head = None;
        self.last = None;
        self.born = None;
    }

    fn step(&mut self, page: &str, target: [f32; 4], animate: bool, now: Instant) -> bool {
        let goal = [target[1], target[1] + target[3], target[0], target[0] + target[2], target[3]];
        let changed = self.page.as_deref() != Some(page);
        let fresh = self.page.is_none();
        // Relayout of the same route (a group above opening, a resize) follows exactly.
        let reset = fresh || !animate || (!changed && goal != self.goal);
        if changed {
            self.page = Some(page.to_owned());
        }
        if fresh {
            self.born = animate.then_some(now);
        }
        if reset {
            for (e, g) in self.edges.iter_mut().zip(goal) {
                e.snap(g);
            }
            self.goal = goal;
            self.last = None;
            return false;
        }
        if goal != self.goal {
            self.down = goal[0] + goal[1] > self.edges[0].v + self.edges[1].v;
            self.goal = goal;
            for (e, g) in self.edges.iter_mut().zip(goal) {
                e.t = g;
            }
            self.last.get_or_insert(now);
        }
        let Some(last) = self.last else { return false };
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        let gains = if self.down { [TRAIL, LEAD, SIDE, SIDE, SIDE] } else { [LEAD, TRAIL, SIDE, SIDE, SIDE] };
        for (e, g) in self.edges.iter_mut().zip(gains) {
            e.step(dt, g);
        }
        let moving = self.edges.iter().any(|e| !e.settled());
        if moving {
            self.last = Some(now);
        } else {
            for e in &mut self.edges {
                e.snap(e.t);
            }
            self.last = None;
        }
        moving
    }

    /// The solid head rides the leading edge; the rest of the stretch is printed as a halftone
    /// wake that thins out behind it.
    fn shape(&mut self, now: Instant) -> Shape {
        let [t, b, l, r, h] = self.edges.map(|e| e.v);
        let span = (b - t).max(1.);
        let hh = h.clamp(1., span);
        let top = if self.down { b - hh } else { t };
        let tail = (span - hh > 1.5).then(|| (if self.down { t } else { b }, top + hh / 2.));
        let born = self.born.map_or(1., |at| expo(now.duration_since(at).as_secs_f32() / BORN_SECS));
        if born >= 1. {
            self.born = None;
        }
        let g = self.goal;
        Shape { head: [l, top, r - l, hh], tail, born, dest: [g[2], g[0], g[3] - g[2], g[4]] }
    }
}

type Ledger = Rc<RefCell<HashMap<String, Bounds<Pixels>>>>;

fn disc(w: &mut Window, x: f32, y: f32, r: f32, color: Hsla) {
    if r <= 0.05 || color.a <= 0.002 {
        return;
    }
    w.paint_quad(
        gpui::fill(Bounds::new(point(px(x - r), px(y - r)), size(px(2. * r), px(2. * r))), color).corner_radii(px(r)),
    );
}

fn bar(w: &mut Window, x: f32, y: f32, width: f32, height: f32, color: Hsla) {
    if height <= 0.05 || color.a <= 0.002 {
        return;
    }
    w.paint_quad(
        gpui::fill(Bounds::new(point(px(x), px(y)), size(px(width), px(height))), color)
            .corner_radii(px(width / 2.)),
    );
}

/// The wake: a hexagonal screen anchored to the list, so the dots stay put like print while the
/// puck passes over them. Dots swell towards the head and taper towards the trailing edge.
fn halftone(w: &mut Window, o: (f32, f32), l: f32, r: f32, from: f32, to: f32, color: Hsla) {
    let g = twilight_ui::nova::pitch(6.).max(2.5);
    let dot = twilight_ui::nova::dot(2.4);
    let len = (to - from).abs();
    if len < 2. || r - l < 4. {
        return;
    }
    let half = (r - l) / 2.;
    let cx = l + half;
    let row = g * 0.866;
    let (y0, y1) = (from.min(to), from.max(to));
    for j in (y0 / row).floor() as i32..=(y1 / row).ceil() as i32 {
        let y = j as f32 * row;
        if y < y0 || y > y1 {
            continue;
        }
        let k = (to - y).abs() / len;
        let rad = dot * (1. - k).max(0.).powf(1.25);
        if rad < 0.3 {
            continue;
        }
        let reach = half * (1. - 0.45 * k) - 3.;
        let shift = if j.rem_euclid(2) == 0 { 0. } else { g / 2. };
        for i in ((cx - reach - shift) / g).floor() as i32..=((cx + reach - shift) / g).ceil() as i32 {
            let x = i as f32 * g + shift;
            let rr = rad * ((reach - (x - cx).abs()) / 5.).clamp(0., 1.);
            if rr >= 0.3 {
                disc(w, o.0 + x, o.1 + y, rr, color);
            }
        }
    }
}

/// Child zero of the list. It is prepainted after every row, reads the rows' bounds from the
/// ledger, springs towards the selected one and paints behind them.
#[allow(clippy::too_many_arguments)]
fn puck(
    track: Entity<Track>,
    ledger: Ledger,
    page: String,
    row: Option<String>,
    group: Option<(String, f32)>,
    fill: Hsla,
    wake: Hsla,
    edge: Hsla,
    glass: Option<twilight_ui::LiquidGlassBox>,
    animate: bool,
) -> impl IntoElement {
    // The look picks the marker: printed pill with a halftone wake, plain pill, or outline.
    let style = twilight_ui::nova::puck();
    let wake_on = style == twilight_theme::NovaPuckStyle::Print && twilight_ui::nova::halftone();
    canvas(
        move |b, w, cx| {
            let rows = std::mem::take(&mut *ledger.borrow_mut());
            let o = b.origin;
            let local = |r: &Bounds<Pixels>| {
                [
                    (r.origin.x - o.x).as_f32(),
                    (r.origin.y - o.y).as_f32(),
                    r.size.width.as_f32(),
                    r.size.height.as_f32(),
                ]
            };
            let child = row.as_ref().and_then(|k| rows.get(k)).map(local);
            let header = group.as_ref().and_then(|(k, f)| Some((local(rows.get(k)?), *f)));
            let full = animate && !w.last_input_was_keyboard() && w.is_visible();
            let now = Instant::now();
            let abs = |r: [f32; 4]| Bounds::new(o + point(px(r[0]), px(r[1])), size(px(r[2]), px(r[3])));
            let (shape, busy) = track.update(cx, |t, _| {
                let target = match header {
                    Some((h, f)) => Some(t.group_target(&page, h, child, f)),
                    None => child,
                };
                t.rows = rows;
                let Some(target) = target else {
                    t.forget();
                    return (None, false);
                };
                let moving = t.step(&page, target, full, now);
                let shape = t.shape(now);
                t.head = Some(abs(shape.head));
                let busy = moving || shape.born < 1.;
                (Some(shape), busy)
            });
            if busy {
                w.request_animation_frame();
            }
            if let Some(s) = &shape
                && cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some()
            {
                twilight_ui::audit::record("navigation-marker".into(), vec![abs(s.head), abs(s.dest)], cx);
            }
            let s = shape?;
            let [l, t, width, h] = s.head;
            let k = 0.86 + 0.14 * s.born;
            let (sw, sh) = (width * k, h * k);
            let bounds = abs([l + (width - sw) / 2., t + (h - sh) / 2., sw, sh]);
            let radius = twilight_ui::nova::radius(sw.min(sh) / 2.).min(sw.min(sh) / 2.);
            let lens = glass.filter(|_| style != twilight_theme::NovaPuckStyle::Outline).map(|lens| {
                let mut node = lens.corner_radius(px(radius)).w(px(sw)).h(px(sh)).into_any_element();
                node.prepaint_as_root(bounds.origin, bounds.size.map(gpui::AvailableSpace::Definite), w, cx);
                node
            });
            Some(((o.x.as_f32(), o.y.as_f32()), s, bounds, radius, lens))
        },
        move |_, data, w, cx| {
            let Some((o, s, bounds, radius, lens)) = data else { return };
            let [l, _, width, _] = s.head;
            if wake_on && let Some((from, to)) = s.tail {
                halftone(w, o, l, l + width, from, to, wake.opacity(s.born));
            }
            if let Some(mut lens) = lens {
                lens.paint(w, cx);
            }
            if style == twilight_theme::NovaPuckStyle::Outline {
                w.paint_quad(
                    gpui::quad(
                        bounds,
                        px(radius),
                        gpui::transparent_black(),
                        px(1.5),
                        edge.opacity(s.born),
                        gpui::BorderStyle::Solid,
                    ),
                );
            } else {
                w.paint_quad(gpui::fill(bounds, fill.opacity(s.born)).corner_radii(px(radius)));
            }
        },
    )
    .absolute()
    .inset_0()
}

// ---------------------------------------------------------------------------------------------
// Drawn marks
// ---------------------------------------------------------------------------------------------

fn sized(c: Canvas<()>, side: f32) -> Canvas<()> {
    c.w(px(side)).h(px(side)).flex_shrink_0()
}

fn origin(b: Bounds<Pixels>) -> ((f32, f32), f32, f32) {
    ((b.origin.x.as_f32(), b.origin.y.as_f32()), b.size.width.as_f32(), b.size.height.as_f32())
}

/// A chevron that turns from right to down as `f` goes from 0 to 1.
fn turn(color: Hsla, side: f32, f: f32, width: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (o, _, _) = origin(b);
                let c = side / 2.;
                let (s, co) = (f.clamp(0., 1.) * PI / 2.).sin_cos();
                let pts: Vec<(f32, f32)> = [(-0.13, -0.29), (0.15, 0.), (-0.13, 0.29)]
                    .iter()
                    .map(|(x, y)| {
                        let (x, y) = (x * side, y * side);
                        (c + x * co - y * s, c + x * s + y * co)
                    })
                    .collect();
                stroke_line(w, o, &pts, false, width, color);
            },
        ),
        side,
    )
}

/// Two bars with round ends, turned by `angle`.
fn plus(color: Hsla, side: f32, angle: f32, width: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (o, _, _) = origin(b);
                let (c, l) = (side / 2., side * 0.36);
                for base in [0., PI / 2.] {
                    let (s, co) = (angle + base).sin_cos();
                    let (a, z) = ((c - l * co, c - l * s), (c + l * co, c + l * s));
                    stroke_line(w, o, &[a, z], false, width, color);
                    disc(w, o.0 + a.0, o.1 + a.1, width / 2., color);
                    disc(w, o.0 + z.0, o.1 + z.1, width / 2., color);
                }
            },
        ),
        side,
    )
}

/// A flat pencil, its tip pointing down and left, tilted by `tilt`.
fn pencil(color: Hsla, side: f32, tilt: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (o, _, _) = origin(b);
                let c = side / 2.;
                let a = 0.75 * PI + tilt;
                let (u, n) = ((a.cos(), a.sin()), (-a.sin(), a.cos()));
                let at = |t: f32, s: f32| (c + (u.0 * t + n.0 * s) * side, c + (u.1 * t + n.1 * s) * side);
                let hw = 0.12;
                fill_polys(
                    w,
                    o,
                    &[
                        vec![at(-0.42, -hw), at(0.1, -hw), at(0.1, hw), at(-0.42, hw)],
                        vec![at(0.17, -hw), at(0.42, 0.), at(0.17, hw)],
                    ],
                    color,
                );
            },
        ),
        side,
    )
}

fn spinner(color: Hsla, side: f32, angle: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (o, _, _) = origin(b);
                let (c, r) = (side / 2., side / 2. - 1.5);
                stroke_line(w, o, &circle_pts(c, c, r, 40), true, 1.6, color.opacity(0.22));
                stroke_line(w, o, &arc_pts(c, c, r, angle, angle + 1.9), false, 2., color);
            },
        ),
        side,
    )
}

fn icon(slot: ThemeIconSlot, custom: Option<&str>, side: f32, color: Hsla) -> AnyElement {
    custom
        .map(|class| twilight_ui::icons::contribution_icon(class, px(side), color))
        .unwrap_or_else(|| twilight_ui::ThemeIcon::new(slot).size(px(28.)).glyph_size(px(side)).color(color).into_any_element())
}

// ---------------------------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------------------------

/// The icon column: every row centres its mark here, so the group lines run straight through.
const AXIS: f32 = 20.;

#[derive(Clone)]
struct Ctx<'a> {
    p: Pal,
    contrast: Option<Hsla>,
    rail: bool,
    row_h: f32,
    child_h: f32,
    text: f32,
    child_text: f32,
    icon: f32,
    label_alpha: Option<f32>,
    keys: Option<&'a Keys>,
    actions: &'a ShellActions,
    ledger: Ledger,
    mo: Mo,
}

impl Ctx<'_> {
    /// Neutral line work for the group trees.
    fn line(&self) -> Hsla {
        self.p.ink.opacity(if self.p.dark { 0.13 } else { 0.12 })
    }

    /// The pressable shell every row shares: audit rect, focus key, hover field and ring.
    #[allow(clippy::too_many_arguments)]
    fn row(&self, key: &str, title: &str, action: ShellAction, h: f32, hover: &Entity<Hover>, hv: f32, c: f32) -> Stateful<Div> {
        let audit = key.to_owned();
        let accent = self.p.accent;
        let shade = self.contrast.filter(|shade| shade.a > 0.08 && c < 1. && hv < 1.);
        let row = div()
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
            .id(SharedString::from(key.to_owned()))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .w_full()
            .h(px(h))
            .rounded_full()
            .bg(self.p.hover_field().opacity(0.8 * hv * (1. - c)))
            .when_some(shade, |row, shade| {
                // Feather only the icon and label. The rest of the row stays clear.
                let width = if self.rail { 23. } else { 44. + title.chars().map(|ch| {
                    self.text * if ch.is_ascii() { 0.56 } else { 1. }
                }).sum::<f32>() };
                row.child(div().absolute().left(px(if self.rail { 5. } else { 8. }))
                    .top(px((h - 14.) * 0.5)).h(px(14.)).w(px(width)).max_w_full()
                    .rounded_full().shadow(vec![gpui::BoxShadow {
                        color: shade.opacity((1. - c) * (1. - hv)),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(12.),
                        spread_radius: px(5.),
                        inset: false,
                    }]))
            })
            .cursor_pointer();
        sidebar_focus::button(row, self.keys, key.to_owned(), title, self.actions.clone(), action)
            .on_hover(track_hover(hover))
            .focus_visible(move |s| s.shadow(ring(accent)))
    }

    /// A transparent layer that reports the row's bounds to the puck and paints its line work.
    fn decor(&self, key: &str, paint: impl FnOnce((f32, f32), f32, f32, &mut Window) + 'static) -> Canvas<()> {
        let (ledger, key) = (self.ledger.clone(), key.to_owned());
        canvas(
            move |b, _, _| {
                ledger.borrow_mut().insert(key, b);
            },
            move |b, _, w, _| {
                let (o, bw, bh) = origin(b);
                paint(o, bw, bh, w)
            },
        )
        .absolute()
        .inset_0()
    }

    /// The icon in its 28px column. Only the selected route takes the accent.
    fn mark(&self, slot: ThemeIconSlot, custom: Option<&str>, hv: f32, c: f32, k: f32) -> AnyElement {
        let p = self.p;
        let fg = mix(mix(p.soft, p.ink, hv), p.accent, c);
        let pop = (1. + 0.06 * hv + 0.1 * (PI * c).sin()) * (0.6 + 0.4 * k);
        posed(
            div()
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(slot, custom, self.icon, fg)),
            pop,
            0.,
            0.,
        )
        .into_any_element()
    }

    fn label(&self, title: &str, size: f32, weight: FontWeight, color: Hsla) -> Div {
        hei(size, weight)
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(color)
            .child(crate::sidebar_motion::label(title, self.label_alpha))
    }

    fn text_ink(&self, hv: f32, c: f32) -> Hsla {
        mix(mix(self.p.soft, self.p.ink, hv), self.p.ink, c)
    }

    fn tip(&self, row: Stateful<Div>, text: &str) -> Stateful<Div> {
        let text = SharedString::from(text.to_owned());
        let (bg, fg) = self.p.hint_colors();
        row.tooltip(move |_, cx| cx.new(|_| Hint { text: text.clone(), bg, fg }).into())
    }

    fn hover(&self, key: &str, w: &mut Window, cx: &mut App) -> (Entity<Hover>, f32) {
        hover(SharedString::from(format!("nova-nav-hv-{key}")), &self.mo, w, cx)
    }

    /// A top-level route: its icon and its name.
    fn item(&self, e: &NavigationPageEntry, c: f32, k: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let key = format!("nav-item-{}", e.id);
        let (hs, hv) = self.hover(&key, w, cx);
        let row = self.row(&key, &e.title, ShellAction::SelectPage(e.id.clone()), self.row_h, &hs, hv, c);
        let deco = self.decor(&key, |_, _, _, _| {});
        let mark = self.mark(slot_for_nav_entry(&e.icon, &e.id), e.custom_icon.as_deref(), hv, c, k);
        if self.rail {
            return self.tip(row.justify_center().child(deco).child(mark), &e.title).into_any_element();
        }
        let label = self.label(&e.title, self.text, FontWeight::MEDIUM, self.text_ink(hv, c));
        row.pl(px(6.))
            .pr(px(14.))
            .gap(px(10.))
            .child(deco)
            .child(mark)
            .child(posed(label, 1., 2. * hv - 10. * (1. - k), 0.))
            .into_any_element()
    }

    /// A group header: its icon, its name and a chevron that turns down as the group unfolds.
    /// Unfolded, a hairline runs from the icon down through the group's pages.
    #[allow(clippy::too_many_arguments)]
    fn header(
        &self,
        gid: &str,
        title: &str,
        expanded: bool,
        f: f32,
        c: f32,
        k: f32,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let key = format!("nav-group-{gid}");
        let (hs, hv) = self.hover(&key, w, cx);
        let row = self
            .row(&key, title, ShellAction::ToggleGroup(gid.to_owned()), self.row_h, &hs, hv, c)
            .aria_expanded(expanded);
        let (rail, p, line) = (self.rail, self.p, self.line());
        let fold = mix(mix(p.mute, p.soft, hv), p.soft, c);
        let deco = self.decor(&key, move |o, bw, bh, w| {
            if rail {
                // A small chevron on the rail keeps the fold readable without a label.
                let (s, co) = (f.clamp(0., 1.) * PI / 2.).sin_cos();
                let (cx, cy, z) = (bw - 7., bh / 2., 2.8);
                let pt = |x: f32, y: f32| (cx + x * co - y * s, cy + x * s + y * co);
                stroke_line(w, o, &[pt(-z * 0.5, -z), pt(z * 0.5, 0.), pt(-z * 0.5, z)], false, 1.4, fold);
            } else if f > 0.001 {
                let y0 = bh / 2. + 13.;
                bar(w, o.0 + AXIS - 0.75, o.1 + y0, 1.5, (bh - y0) * f, line);
            }
        });
        let lead = match gid {
            "streaming" => ThemeIconSlot::NavigationStreaming,
            "connect" | "network" => ThemeIconSlot::NavigationNetwork,
            _ => ThemeIconSlot::NavigationSongs,
        };
        let mark = self.mark(lead, None, hv, c, k);
        if rail {
            return self.tip(row.justify_center().child(deco).child(mark), title).into_any_element();
        }
        let label = self.label(title, self.text, FontWeight::MEDIUM, self.text_ink(hv, c));
        row.pl(px(6.))
            .pr(px(12.))
            .gap(px(10.))
            .child(deco)
            .child(mark)
            .child(posed(label, 1., 2. * hv - 10. * (1. - k), 0.))
            .child(turn(fold, 12., f, 1.5))
            .into_any_element()
    }

    /// One page inside a group: a small station on the group's hairline.
    #[allow(clippy::too_many_arguments)]
    fn station(
        &self,
        e: &NavigationPageEntry,
        last: bool,
        c: f32,
        lk: f32,
        k: f32,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let key = format!("nav-child-{}", e.id);
        let (hs, hv) = self.hover(&key, w, cx);
        let row = self.row(&key, &e.title, ShellAction::SelectPage(e.id.clone()), self.child_h, &hs, hv, c);
        let (rail, p, line) = (self.rail, self.p, self.line());
        let pop = back(lk);
        let deco = self.decor(&key, move |o, _, bh, w| {
            if rail {
                return;
            }
            let cy = bh / 2.;
            let r = ((2. + 0.6 * hv) * (1. - c) + 3. * c) * pop;
            let gap = r + 4.;
            bar(w, o.0 + AXIS - 0.75, o.1, 1.5, cy - gap, line);
            if !last {
                bar(w, o.0 + AXIS - 0.75, o.1 + cy + gap, 1.5, bh - cy - gap, line);
            }
            disc(w, o.0 + AXIS, o.1 + cy, r, mix(mix(p.mute, p.soft, hv), p.accent, c));
        });
        if rail {
            let mark = self.mark(slot_for_nav_entry(&e.icon, &e.id), e.custom_icon.as_deref(), hv, c, k.min(expo(lk)));
            return self.tip(row.justify_center().child(deco).child(mark), &e.title).into_any_element();
        }
        let shift = 2. * hv - 8. * (1. - expo(lk)) - 10. * (1. - k);
        let label = self.label(&e.title, self.child_text, FontWeight::MEDIUM, self.text_ink(hv, c));
        row.pl(px(44.)).pr(px(14.)).child(deco).child(posed(label, 1., shift, 0.)).into_any_element()
    }
}

// ---------------------------------------------------------------------------------------------
// The menu
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    model: &ShellViewModel,
    geometry: &SideMenuGeometry,
    actions: &ShellActions,
    theme: Option<&twilight_ui::ActiveThemeState>,
    nav_glass: Option<&Arc<twilight_gpu_fx::LiquidGlassSurface>>,
    keys: Option<&Keys>,
    widgets: Option<SidebarWidgetsState>,
    label_alpha: Option<f32>,
    w: &mut Window,
    cx: &mut App,
    player_bar: Option<ShellRect>,
) -> AnyElement {
    let profile = resolve_preset_shell_profile(model.preset_id);
    let rail = geometry.style == SideMenuStyle::Rail;
    let mo = Mo::entrance(
        "nova-nav-motion",
        crate::control_transition::animation_enabled(w, cx) && model.bar_motion_ms > 120,
        w,
        cx,
    );
    let p = Pal::keyed("nova-nav-shade", None, &mo, w, cx);
    let locale = model.locale;

    // The surface follows the same theme layers as the classic menu.
    let mut density = 1f32;
    let mut icon_scale = 1f32;
    let mut show_brand = model.show_navigation_brand;
    let mut body = 14f32;
    let mut bg: Hsla = gpui::transparent_black();
    let mut lens = None;
    let mut marker = None;
    let mut shadow = None;
    let mut skin = None;
    if let Some(th) = theme {
        density = th.ui_density.scale();
        body = th.tokens.length("typography.bodySize", model.window.width).as_f32();
        let layer = th.layer_for(twilight_theme::AppearanceLayerScope::Navigation);
        if let Some(fill) = layer.body_fill {
            bg = fill;
        } else if layer.material_mode == twilight_theme::ComponentMaterialMode::Solid {
            bg = th.tokens.color("surface.card");
        } else if matches!(
            layer.material_mode,
            twilight_theme::ComponentMaterialMode::Frosted | twilight_theme::ComponentMaterialMode::LiquidGlass
        ) {
            bg = th.palette.glass_bg;
        }
        shadow = layer.effect_shadow.clone();
        if layer.skin_enabled {
            skin = Some(layer.clone());
        }
        (lens, marker) = crate::side_menu::navigation_glass(th, &layer, nav_glass);
        if let Some(modes) = &th.runtime.modes.navigation {
            if let Some(sc) = modes.icon_scale {
                icon_scale = match sc {
                    twilight_theme::ThemeIconScale::Sm => 0.85,
                    twilight_theme::ThemeIconScale::Md => 1.0,
                    twilight_theme::ThemeIconScale::Lg => 1.18,
                };
            }
            if let Some(logo) = modes.logo {
                show_brand = logo == twilight_theme::ThemeNavigationLogo::Show;
            }
        }
    }
    // Without a theme layer fill, the Nova look decides whether the menu is a sheet.
    let mut over_picture = false;
    if bg.a < 0.01 && lens.is_none() {
        bg = match twilight_ui::nova::sidebar() {
            twilight_theme::NovaSidebarFill::Clear => {
                over_picture = skin.is_none() && twilight_ui::ActiveThemeState::nova_wallpaper(w, cx).is_some();
                bg
            }
            twilight_theme::NovaSidebarFill::Paper => twilight_ui::nova::paper(p.lift),
            twilight_theme::NovaSidebarFill::Tint => {
                twilight_ui::nova::paper(mix(p.page, p.accent, if p.dark { 0.16 } else { 0.11 }))
            }
        };
    }
    let body = if body.is_finite() && body > 0. { body } else { 14. };
    let scale = if geometry.style == SideMenuStyle::Compact { 0.9 } else { 1. };

    // Last frame's puck and rows tell each row how much of the puck is under it right now.
    let track = w.use_keyed_state("nova-nav-track", cx, |_, _| Track::default());
    let exact = !mo.on || w.last_input_was_keyboard();
    let (head, seen) = {
        let t = track.read(cx);
        (t.head, t.rows.clone())
    };
    let visible: Vec<&NavigationPageEntry> = model.pages.iter().filter(|e| e.visible).collect();
    let ctx = Ctx {
        p,
        contrast: None,
        rail,
        row_h: (geometry.row_height_px * density).max(30.),
        child_h: (geometry.child_row_height_px * density).max(28.),
        text: body * scale,
        child_text: body * 0.95 * scale,
        icon: 18. * icon_scale,
        label_alpha,
        keys,
        actions,
        ledger: Rc::default(),
        mo: mo.clone(),
    };
    // Reuse the puck's measured rows: the artwork under a label can be very
    // different from the rest of the column. Keep the puck's own foreground.
    let row_ctx = |key: &str, w: &Window, cx: &App| {
        let mut row = ctx.clone();
        if over_picture && let Some(wall) = twilight_ui::ActiveThemeState::nova_wallpaper(w, cx) {
            let rect = seen.get(key).map(|b| {
                let ((x, y), width, height) = origin(*b);
                [x, y + height * 0.22, width.min(128.), height * 0.56]
            }).unwrap_or([geometry.bounds.x, geometry.bounds.y, geometry.bounds.width, geometry.bounds.height]);
            if let Some(sample) = wall.ink(rect) {
                row.p.soft = sample.ink;
                row.p.mute = sample.ink.opacity(0.86);
                row.contrast = Some(sample.backing);
            }
        }
        row
    };
    let cover = |key: &str, active: bool| -> f32 {
        let flag = if active { 1. } else { 0. };
        if exact {
            return flag;
        }
        match (head, seen.get(key)) {
            (Some(h), Some(r)) if h.right() > r.left() && h.left() < r.right() => {
                let overlap = (h.bottom().min(r.bottom()) - h.top().max(r.top())).as_f32();
                smooth(0.2, 0.8, overlap / r.size.height.as_f32().max(1.))
            }
            (Some(_), Some(_)) => 0.,
            _ => flag,
        }
    };

    // Rows and headers fan in one after another as the menu opens.
    let mut slots: Vec<&str> = Vec::new();
    let mut n = 0usize;
    for e in &visible {
        match e.group_id.as_deref().filter(|_| e.group_title.is_some()) {
            Some(g) if slots.contains(&g) => {}
            Some(g) => {
                slots.push(g);
                n += 1;
            }
            None => n += 1,
        }
    }
    let span = 1. + 0.06 * n.saturating_sub(1) as f32;
    let a = label_alpha.unwrap_or(1.).clamp(0., 1.);
    let open = |i: usize| quart((a * span - i as f32 * 0.06).clamp(0., 1.));

    let mut items: Vec<AnyElement> = Vec::new();
    let mut active_row = None;
    let mut active_group = None;
    let mut done: Vec<String> = Vec::new();
    let mut slot = 0usize;
    for e in &visible {
        let Some((gid, title)) = e.group_id.as_ref().zip(e.group_title.as_ref()) else {
            let key = format!("nav-item-{}", e.id);
            let active = e.id == model.active_page_id;
            if active {
                active_row = Some(key.clone());
            }
            items.push(row_ctx(&key, w, cx).item(e, cover(&key, active), open(slot), w, cx));
            slot += 1;
            continue;
        };
        if done.contains(gid) {
            continue;
        }
        done.push(gid.clone());
        let k = open(slot);
        slot += 1;
        let kids: Vec<&NavigationPageEntry> =
            visible.iter().copied().filter(|p| p.group_id.as_deref() == Some(gid.as_str())).collect();
        let expanded = model.expanded_groups.iter().any(|g| g == gid);
        let contains = kids.iter().any(|p| p.id == model.active_page_id);
        let beat = mo.beat(Some(run(SharedString::from(format!("nova-nav-open-{gid}")), expanded as u64, w, cx)));
        let body = if expanded {
            let mut col = div().relative().flex().flex_col();
            col = if rail { col.py(px(4.)).rounded(twilight_ui::nova::rad(22.)).bg(p.field) } else { col.pb(px(4.)) };
            let last = kids.len().saturating_sub(1);
            for (i, kid) in kids.iter().enumerate() {
                let key = format!("nav-child-{}", kid.id);
                let c = cover(&key, kid.id == model.active_page_id);
                let lk = beat.lin(0.02 + i as f32 * 0.035, 0.46);
                col = col.child(row_ctx(&key, w, cx).station(kid, i == last, c, lk, k, w, cx));
            }
            Some(col.into_any_element())
        } else {
            None
        };
        let (f, body) = inline_disclosure(&format!("sidebar-group-{gid}"), body, model.bar_motion_ms, 0., w, cx);
        let header_key = format!("nav-group-{gid}");
        if contains {
            active_row = Some(format!("nav-child-{}", model.active_page_id));
            active_group = Some((header_key.clone(), f));
        }
        let c = cover(&header_key, contains && !expanded);
        let header = row_ctx(&header_key, w, cx).header(gid, title, expanded, f, c, k, w, cx);
        items.push(div().flex().flex_col().flex_shrink_0().child(header).children(body).into_any_element());
    }

    if visible.is_empty() {
        items.push(empty_state(&ctx, locale, w, cx));
    }

    let populated_widgets = widgets.as_ref().is_some_and(|s| !s.entries.is_empty());
    items.push(nova_widgets(
        widgets,
        model.bar_motion_ms,
        rail,
        p.ink,
        NovaWidgetInk { field: p.field, hover: p.hover_field(), accent: p.accent, hair: p.hair },
        actions.clone(),
    ));

    let count = items.len();
    let list = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .gap(px(3.))
        .p(px(3.))
        .with_dynamic_prepaint_order(move |_, _| (1..=count).chain([0]).collect())
        .id("side-menu-nav")
        .overflow_y_scroll()
        .when(!populated_widgets, |d| d.pb(px(8.)))
        .child(puck(
            track.clone(),
            ctx.ledger.clone(),
            model.active_page_id.clone(),
            active_row,
            active_group,
            if marker.is_some() { p.accent.opacity(0.16) } else { p.solid },
            mix(p.solid, p.accent, 0.4),
            mix(p.ink, p.accent, 0.35).opacity(0.7),
            marker,
            mo.on,
        ))
        .children(items);

    // Footer: the dock sits on the player bar's baseline. The bar normally keeps clear of the
    // sidebar; if a layout still puts it under the dock, the classic clearance lifts the dock.
    let base = crate::player_bar::STANDARD_PLAYER_BOTTOM_PX;
    let mut bottom_pad = base.max(geometry.clearance.side_menu_tools_clearance);
    let mut measure = None;
    if model.custom_layout.is_none() {
        let covered = w.use_keyed_state("sidebar-tools-covered", cx, |_, _| bottom_pad > base);
        let bar = player_bar.filter(|b| b.y < geometry.bounds.bottom() && b.bottom() > geometry.bounds.y);
        bottom_pad = bar.filter(|_| *covered.read(cx)).map_or(base, |b| {
            (geometry.bounds.bottom() - b.y + SIDE_MENU_OVERLAP_GAP_PX).round().max(base)
        });
        if let Some(bar) = bar {
            measure = Some((ToolInk::default(), bar, covered));
        }
    }
    let ink = measure.as_ref().map(|(ink, _, _)| ink.clone());
    let mut foot = footer(&ctx, model, locale, ink, w, cx).pb(px(bottom_pad));
    if let Some((ink, bar, covered)) = measure {
        foot = foot.on_children_prepainted(move |_, w, cx| {
            let overlaps = covers_tools(bar, &ink.0.borrow());
            if *covered.read(cx) != overlaps {
                covered.update(cx, |v, _| *v = overlaps);
                w.request_layout_retry();
            }
        });
    }

    let mut container = div()
        .id("side-menu")
        .relative()
        .occlude()
        .flex()
        .flex_col()
        .w(px(geometry.bounds.width))
        .h(px(geometry.bounds.height))
        .bg(if lens.is_some() { gpui::transparent_black() } else { bg })
        .overflow_hidden();
    let radii = if lens.is_some() {
        crate::metrics::ShellCornerRadii::all(crate::side_menu::GLASS_NAV_RADIUS)
    } else {
        geometry.outer_radii
    };
    container.style().corner_radii = radii.to_gpui_refinement();
    if let Some(shadow) = shadow {
        container = container.shadow(vec![shadow]);
    } else if lens.is_some() && let Some(theme) = theme {
        container = container.shadow(theme.palette.glass_shadow.clone());
    }
    if let Some(layer) = skin {
        container = container.child(
            twilight_ui::appearance_skin::AppearanceSkin::new(twilight_theme::AppearanceLayerScope::Navigation)
                .layer(layer),
        );
    }
    if let Some(lens) = lens {
        container = container.child(lens);
    } else if profile.navigation.right_border_px > 0. {
        container = container.border_r(px(profile.navigation.right_border_px)).border_color(p.hair);
    }
    if show_brand {
        static BRAND: std::sync::LazyLock<Arc<gpui::Image>> = std::sync::LazyLock::new(|| {
            Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                include_bytes!("../../../resources/icon.png").to_vec(),
            ))
        });
        container = container.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .h(px(56.))
                .px(px(if rail { 0. } else { 18. }))
                .when(rail, |d| d.justify_center())
                .gap(px(10.))
                .child(gpui::img(BRAND.clone()).size(px(26.)).object_fit(gpui::ObjectFit::Contain))
                .when(!rail, |d| d.child(figure(14., FontWeight::BOLD).text_color(p.ink).child("Twilight Echo"))),
        );
    }
    container = container
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .pt(px(if rail { 9. } else { 11. }))
                .px(px(if rail { 5. } else { 9. }))
                .child(list),
        )
        .when(!model.appearance_reference_preview, |d| d.child(foot));
    mo.schedule(w);
    container.into_any_element()
}

/// Shown when every page is hidden: one quiet pill that opens the page editor.
fn empty_state(ctx: &Ctx, locale: twilight_core::AppLocale, w: &mut Window, cx: &mut App) -> AnyElement {
    let key = "nav-empty-edit";
    let title = tr(locale, "添加常用页面", "Add Pages");
    let p = ctx.p;
    let (hs, hv) = ctx.hover(key, w, cx);
    let row = ctx
        .row(key, title, ShellAction::OpenNavigationEditor, if ctx.rail { 44. } else { 48. }, &hs, hv, 0.)
        .bg(mix(p.field, p.hover_field(), hv));
    let glyph = div()
        .size(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(plus(p.accent, 14., hv * PI / 2., 1.8));
    if ctx.rail {
        return ctx.tip(row.justify_center().child(glyph), title).into_any_element();
    }
    row.pl(px(10.))
        .pr(px(14.))
        .gap(px(8.))
        .child(glyph)
        .child(ctx.label(title, ctx.text, FontWeight::MEDIUM, p.ink))
        .into_any_element()
}

/// The dock: a hairline, the scan status while a scan runs, and the import pill beside a round
/// page-editor key.
fn footer(
    ctx: &Ctx,
    model: &ShellViewModel,
    locale: twilight_core::AppLocale,
    ink: Option<ToolInk>,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let (p, rail) = (ctx.p, ctx.rail);
    let record = |el: Div, ink: Option<ToolInk>| {
        el.when_some(ink, |d, ink| {
            d.on_children_prepainted(move |bounds, _, _| {
                for b in bounds {
                    ink.record(b);
                }
            })
        })
    };
    let mut foot = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(10.))
        .px(px(if rail { 14. } else { 12. }))
        .pt(px(8.))
        .child(div().mx(px(6.)).h(px(1.)).flex_shrink_0().bg(p.hair));

    if let Some(scan) = &model.scanning_label {
        let phase = drive("nova-nav-scan", 1.15, &ctx.mo, w, cx);
        let chip = div()
            .id("nova-nav-scan")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(30.))
            .min_w_0()
            .rounded_full()
            .bg(p.field)
            .when(rail, |d| d.w_full().justify_center())
            .when(!rail, |d| d.px(px(12.)))
            .child(spinner(p.accent, 14., phase * TAU))
            .when(!rail, |d| {
                d.child(hei(12., FontWeight::MEDIUM).text_color(p.mute).truncate().min_w_0().child(scan.clone()))
            });
        let chip = if rail { ctx.tip(chip, scan) } else { chip };
        foot = foot.child(record(div().flex().min_w_0().child(chip), ink.clone()));
    }

    let import_title = tr(locale, "导入歌曲", "Import Music");
    let (hs, hv) = ctx.hover("nav-tool-import", w, cx);
    let import = ctx
        .row("nav-tool-import", import_title, ShellAction::OpenImportDialog, 44., &hs, hv, 0.)
        .flex_shrink_0()
        .bg(mix(p.field, p.hover_field(), hv));
    let glyph = div()
        .size(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(plus(mix(p.soft, p.accent, hv), 14., hv * PI / 2., 1.8));
    let import = if rail {
        ctx.tip(import.w(px(44.)).justify_center().child(glyph), import_title)
    } else {
        import
            .w_auto()
            .flex_shrink(1.)
            .min_w_0()
            .pl(px(10.))
            .pr(px(16.))
            .gap(px(6.))
            .child(glyph)
            .child(
                hei(13.5, FontWeight::MEDIUM)
                    .text_color(mix(p.soft, p.ink, hv))
                    .truncate()
                    .min_w_0()
                    .child(crate::sidebar_motion::label(import_title, ctx.label_alpha)),
            )
    };

    let edit_title = tr(locale, "编辑页面", "Edit Pages");
    let (hs, hv) = ctx.hover("nav-tool-edit-pages", w, cx);
    let edit = ctx
        .row("nav-tool-edit-pages", edit_title, ShellAction::OpenNavigationEditor, 44., &hs, hv, 0.)
        .w(px(44.))
        .flex_shrink_0()
        .justify_center()
        .bg(mix(p.field, p.hover_field(), hv))
        .child(pencil(mix(p.soft, p.ink, hv), 17., -0.38 * hv));
    let edit = ctx.tip(edit, edit_title);

    let dock = div()
        .flex()
        .gap(px(8.))
        .min_w_0()
        .when(rail, |d| d.flex_col().items_center())
        .when(!rail, |d| d.flex_row().items_center())
        .child(import)
        .child(edit);
    foot.child(record(dock, ink))
}
