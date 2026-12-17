//! Echo's search: one question over a quiet halftone horizon, a liquid kind switch, sonar
//! rings on every search, flat print stages for opened collections and rows that rise in.
use super::*;
use crate::echo::*;
use gpui::{Canvas, Element, FontFeatures, GlobalElementId, InspectorElementId, LayoutId, Rgba};
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    hash::{Hash, Hasher},
    rc::Rc,
    time::Instant,
};
use twilight_ui::css_motion::translated_target;

const DESK_WIDTH: f32 = 704.;
/// How long one sonar ring travels before it is gone.
const PING_SECS: f32 = 1.5;

fn motion_on(w: &Window, cx: &App) -> bool {
    crate::control_transition::animation_enabled(w, cx)
}

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------

fn accent(kind: StreamingSearchKind, p: Paper) -> Hsla {
    let c = match kind {
        StreamingSearchKind::Songs => p.selected,
        StreamingSearchKind::Albums => hex(if p.dark { 0xc9aaff } else { 0x7041ad }),
        StreamingSearchKind::Playlists => hex(if p.dark { 0xffa37e } else { 0xbc442a }),
        StreamingSearchKind::Artists => hex(if p.dark { 0x79d8c1 } else { 0x077565 }),
    };
    // Each kind keeps its own hue; the look sets how strong the hues are.
    Hsla { s: (c.s * twilight_ui::nova::chroma()).clamp(0., 1.), ..c }
}

/// Text that sits on a solid accent.
fn on_color(c: Hsla) -> Hsla {
    let r: Rgba = c.into();
    if 0.2126 * r.r + 0.7152 * r.g + 0.0722 * r.b > 0.55 {
        hex(0x17171b)
    } else {
        hex(0xfbfbfa)
    }
}

/// The neutral inks of the page: body, secondary, hairlines and the two field tones.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub(super) page: Hsla,
    pub(super) ink: Hsla,
    pub(super) mute: Hsla,
    pub(super) soft: Hsla,
    pub(super) hair: Hsla,
    pub(super) field: Hsla,
    pub(super) lift: Hsla,
    pub(super) dark: bool,
}

impl Ink {
    pub(super) fn of(p: Paper) -> Self {
        let (page, ink, dark) = (p.page, p.ink, p.dark);
        Self {
            page,
            ink,
            dark,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            soft: mix(ink, page, twilight_ui::nova::mute(0.2)),
            hair: ink.opacity(twilight_ui::nova::hair(if dark { 0.12 } else { 0.1 })),
            field: mix(page, ink, if dark { 0.06 } else { 0.04 }),
            lift: if dark { mix(page, ink, 0.08) } else { mix(page, gpui::white(), 0.8) },
        }
    }
}

/// One accent and the flat tones printed from it.
#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub(super) accent: Hsla,
    pub(super) on: Hsla,
    pub(super) wash: Hsla,
    pub(super) paper: Hsla,
    pub(super) solid: Hsla,
}

fn tone(accent: Hsla, p: Paper) -> Tone {
    let tint = twilight_ui::nova::tint();
    Tone {
        accent,
        on: on_color(accent),
        wash: accent.opacity((if p.dark { 0.14 } else { 0.1 }) * tint.clamp(0.25, 1.6)),
        paper: mix(p.page, accent, (if p.dark { 0.1 } else { 0.08 }) * tint),
        solid: mix(p.page, accent, if p.dark { 0.18 } else { 0.11 }),
    }
}

/// The tone of what is on screen: an opened collection keeps its own colour.
pub(super) fn page_tone(model: &StreamingPageModel, p: Paper) -> Tone {
    let kind = model
        .search_status
        .detail
        .as_ref()
        .map_or(model.search_kind, |d| d.kind);
    tone(accent(kind, p), p)
}

fn ring(c: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: c.opacity(0.38),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(3.),
        inset: false,
    }]
}

fn kind_index(kind: StreamingSearchKind) -> usize {
    StreamingSearchKind::all()
        .iter()
        .position(|k| *k == kind)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Pose and type
// ---------------------------------------------------------------------------------------------

/// Scales and shifts a finished element at paint time. Layout and hitboxes stay put, so a hover
/// lift never pulls the element out from under the pointer.
struct Posed {
    child: AnyElement,
    scale: f32,
    x: f32,
    y: f32,
    pivot: (f32, f32),
}

impl Element for Posed {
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
        self.child.prepaint(w, cx);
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
        let pivot = point(
            bounds.origin.x + bounds.size.width * self.pivot.0,
            bounds.origin.y + bounds.size.height * self.pivot.1,
        );
        w.paint_transformed_layer(pivot, self.scale, point(px(self.x), px(self.y)), |w| {
            self.child.paint(w, cx)
        });
    }
}

fn posed_at(el: impl IntoElement, scale: f32, x: f32, y: f32, pivot: (f32, f32)) -> AnyElement {
    if (scale - 1.).abs() < 1e-4 && x.abs() < 0.01 && y.abs() < 0.01 {
        return el.into_any_element();
    }
    Posed {
        child: el.into_any_element(),
        scale: if scale.is_finite() { scale.max(0.01) } else { 1. },
        x,
        y,
        pivot,
    }
    .into_any_element()
}

fn posed(el: impl IntoElement, scale: f32, x: f32, y: f32) -> AnyElement {
    posed_at(el, scale, x, y, (0.5, 0.5))
}

/// Fades a block in while it settles from `dist` pixels below.
fn rise(el: Div, k: f32, dist: f32) -> AnyElement {
    if k >= 0.999 {
        el.into_any_element()
    } else {
        posed(el.opacity(k.max(0.)), 1., 0., dist * (1. - k))
    }
}

fn hei(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::hei())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * twilight_ui::nova::leading(1.45)).round()))
}

fn figure(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::num())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * 1.1).round()))
        .whitespace_nowrap()
        .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
}

// ---------------------------------------------------------------------------------------------
// Timelines
// ---------------------------------------------------------------------------------------------

struct Run {
    sig: u64,
    at: Instant,
}

/// Seconds since `sig` last changed. The clock is dropped with its element, so a view that
/// leaves and returns plays its entrance again.
pub(super) fn run(key: impl Into<ElementId>, sig: u64, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| Run {
        sig,
        at: Instant::now(),
    });
    state.update(cx, |s, _| {
        if s.sig != sig {
            s.sig = sig;
            s.at = Instant::now();
        }
        s.at.elapsed().as_secs_f32()
    })
}

pub(super) fn signature(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------------------------------------
// Marks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    Play,
    Prev,
    Next,
    Retry,
    Stop,
}

fn mark(m: Mark, color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            match m {
                Mark::Play => fill_polys(
                    w,
                    o,
                    &[vec![(s * 0.24, s * 0.1), (s * 0.92, s * 0.5), (s * 0.24, s * 0.9)]],
                    color,
                ),
                Mark::Prev => stroke_line(
                    w,
                    o,
                    &[(s * 0.62, s * 0.18), (s * 0.3, s * 0.5), (s * 0.62, s * 0.82)],
                    false,
                    1.8,
                    color,
                ),
                Mark::Next => stroke_line(
                    w,
                    o,
                    &[(s * 0.38, s * 0.18), (s * 0.7, s * 0.5), (s * 0.38, s * 0.82)],
                    false,
                    1.8,
                    color,
                ),
                Mark::Retry => {
                    let (c, r) = (s / 2., s * 0.34);
                    let (a0, a1) = (-PI * 0.3, PI * 1.3);
                    stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 1.8, color);
                    let (ex, ey) = (c + r * a1.cos(), c + r * a1.sin());
                    let (tx, ty) = (-a1.sin(), a1.cos());
                    let (nx, ny) = (a1.cos(), a1.sin());
                    let h = s * 0.17;
                    fill_polys(
                        w,
                        o,
                        &[vec![
                            (ex + tx * h, ey + ty * h),
                            (ex + nx * h, ey + ny * h),
                            (ex - nx * h, ey - ny * h),
                        ]],
                        color,
                    );
                }
                Mark::Stop => {
                    stroke_line(w, o, &[(s * 0.26, s * 0.26), (s * 0.74, s * 0.74)], false, 1.8, color);
                    stroke_line(w, o, &[(s * 0.74, s * 0.26), (s * 0.26, s * 0.74)], false, 1.8, color);
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A chevron that turns from down to up as `flip` goes from 0 to 1.
fn chevron_mark(color: Hsla, side: f32, flip: f32, width: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let k = cubic_io(flip);
            let (l, r) = (side * 0.2, side * 0.8);
            let (edge, tip) = (side * (0.36 + 0.28 * k), side * (0.64 - 0.28 * k));
            stroke_line(w, o, &[(l, edge), (side / 2., tip), (r, edge)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A tick that draws itself from its short arm to its long arm.
fn tick_mark(color: Hsla, side: f32, k: f32, width: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let k = k.clamp(0., 1.);
            if k <= 0.001 {
                return;
            }
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let p = [(side * 0.2, side * 0.52), (side * 0.42, side * 0.74), (side * 0.82, side * 0.3)];
            let l1 = ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt();
            let l2 = ((p[2].0 - p[1].0).powi(2) + (p[2].1 - p[1].1).powi(2)).sqrt();
            let d = k * (l1 + l2);
            let mut pts = vec![p[0]];
            if d <= l1 {
                let t = d / l1;
                pts.push((p[0].0 + (p[1].0 - p[0].0) * t, p[0].1 + (p[1].1 - p[0].1) * t));
            } else {
                let t = (d - l1) / l2;
                pts.push(p[1]);
                pts.push((p[1].0 + (p[2].0 - p[1].0) * t, p[1].1 + (p[2].1 - p[1].1) * t));
            }
            stroke_line(w, o, &pts, false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A dashed ring: the shape that is missing from a set.
fn hollow(color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (c, r) = (side / 2., side / 2. - 1.2);
            for n in 0..12 {
                let a0 = n as f32 / 12. * TAU - PI / 2.;
                stroke_line(w, o, &arc_pts(c, c, r, a0, a0 + TAU / 26.), false, 1.7, color);
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Four still bars for the track that is loaded in the player.
fn eq_mark(color: Hsla, k: f32) -> Div {
    let mut row = div().flex().items_end().gap(px(2.)).h(px(14.));
    for r in [0.45, 0.9, 0.62, 0.34] {
        row = row.child(
            div()
                .w(px(3.))
                .h(px(14. * r * (0.3 + 0.7 * k)))
                .rounded_full()
                .bg(color),
        );
    }
    row
}

/// Strokes a circle, leaving out every part outside `keep`.
fn ring_clipped(
    w: &mut Window,
    o: (f32, f32),
    c: (f32, f32),
    r: f32,
    width: f32,
    color: Hsla,
    keep: &dyn Fn(f32, f32) -> bool,
) {
    let n = ((r * 0.6) as usize).clamp(64, 320);
    let mut seg: Pts = Vec::new();
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let p = (c.0 + r * a.cos(), c.1 + r * a.sin());
        if keep(p.0, p.1) {
            seg.push(p);
        } else {
            if seg.len() >= 2 {
                stroke_line(w, o, &seg, false, width, color);
            }
            seg.clear();
        }
    }
    if seg.len() >= 2 {
        stroke_line(w, o, &seg, false, width, color);
    }
}

fn vinyl_body(dark: bool) -> Hsla {
    hex(if dark { 0x0c0c0f } else { 0x1b1b20 })
}

/// A flat record: deep body, fine grooves, a fixed sheen and a two-tone label.
#[allow(clippy::too_many_arguments)]
fn vinyl(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, angle: f32, body: Hsla, label: (Hsla, Hsla), hole: Hsla) {
    dot(w, o, c, r, body);
    let groove = hex(0xffffff).opacity(0.07);
    for f in [0.93_f32, 0.86, 0.79, 0.72, 0.65, 0.58, 0.51] {
        stroke_line(w, o, &circle_pts(c.0, c.1, r * f, 120), true, 0.8, groove);
    }
    let sheen = hex(0xffffff).opacity(0.08);
    for base in [-2.25_f32, -2.25 + PI] {
        let mut p = vec![c];
        p.extend(arc_pts(c.0, c.1, r * 0.96, base - 0.3, base + 0.3));
        fill_polys(w, o, &[p], sheen);
    }
    let lr = r * 0.36;
    dot(w, o, c, lr, label.0);
    let mut half = vec![c];
    half.extend(arc_pts(c.0, c.1, lr, angle, angle + PI));
    fill_polys(w, o, &[half], label.1);
    let m = angle + PI * 1.5;
    dot(w, o, (c.0 + lr * 0.62 * m.cos(), c.1 + lr * 0.62 * m.sin()), lr * 0.11, label.1);
    stroke_line(w, o, &circle_pts(c.0, c.1, lr, 96), true, 1., hex(0x000000).opacity(0.12));
    dot(w, o, c, (r * 0.03).max(2.4), hole);
}

/// A flat sleeve with the first letter, for items without artwork.
fn tile(title: &str, edge: f32, radius: f32, tn: Tone) -> AnyElement {
    let initial: String = title
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    div()
        .size(px(edge))
        .rounded(px(radius))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(tn.solid)
        .child(
            hei(edge * 0.38, FontWeight::BOLD)
                .line_height(px(edge * 0.5))
                .text_color(tn.accent)
                .child(initial),
        )
        .into_any_element()
}

fn picture(source: Option<&str>, title: &str, edge: f32, radius: f32, tn: Tone, dark: bool) -> AnyElement {
    match source.filter(|s| !s.is_empty()) {
        Some(src) => cover_image(Some(src), px(edge), px(radius), dark),
        None => tile(title, edge, radius, tn),
    }
}

// ---------------------------------------------------------------------------------------------
// Pills
// ---------------------------------------------------------------------------------------------

/// A 44px pill. The primary is a solid accent; the secondary is a wash that fills on hover.
#[allow(clippy::too_many_arguments)]
pub(super) fn button(
    id: &str,
    label: &str,
    primary: bool,
    enabled: bool,
    action: StreamingAction,
    glyph_mark: Option<Mark>,
    tint: Hsla,
    p: Paper,
    bus: &StreamingActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ink = Ink::of(p);
    let mo = Mo::entrance("search-echo-pills", motion_on(w, cx), w, cx);
    let (over, hv) = hover(format!("search-echo-pill-{id}"), &mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let on = on_color(tint);
    let wash = tint.opacity(if p.dark { 0.16 } else { 0.1 });
    let (bg, fg) = if primary {
        (mix(tint, ink.ink, 0.12 * hv), on)
    } else {
        (mix(wash, tint, hv), mix(tint, on, hv))
    };
    let nudge = match glyph_mark {
        Some(Mark::Prev) => -2. * hv,
        Some(Mark::Next | Mark::Play) => 2. * hv,
        _ => 0.,
    };
    let trailing = glyph_mark == Some(Mark::Next);
    let icon = glyph_mark.map(|m| posed(mark(m, fg, 14.), 1., nudge, 0.));
    let mut el = control(id.to_owned(), enabled, action, bus, w, cx)
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .h(px(44.))
        .px(px(20.))
        .gap(px(9.))
        .flex_shrink_0()
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .focus_visible(move |s| s.shadow(ring(tint)))
        .on_hover(track_hover(&over));
    let text = hei(14., FontWeight::SEMIBOLD)
        .line_height(px(20.))
        .whitespace_nowrap()
        .child(label.to_owned());
    el = if trailing {
        el.child(text).children(icon)
    } else {
        el.children(icon).child(text)
    };
    mo.schedule(w);
    posed(el, 1. + 0.035 * hv, 0., 0.)
}

// ---------------------------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------------------------

fn prompt(kind: StreamingSearchKind, locale: UiLocale) -> (&'static str, &'static str) {
    match kind {
        StreamingSearchKind::Songs => (
            l(locale, "哪首歌？", "a song"),
            l(locale, "输入歌名、歌手或专辑", "Song, artist or album"),
        ),
        StreamingSearchKind::Albums => (
            l(locale, "哪张专辑？", "an album"),
            l(locale, "输入专辑名或歌手名", "Album or artist"),
        ),
        StreamingSearchKind::Playlists => (
            l(locale, "哪个歌单？", "a playlist"),
            l(locale, "输入歌单名", "Playlist name"),
        ),
        StreamingSearchKind::Artists => (
            l(locale, "谁的歌？", "an artist"),
            l(locale, "输入歌手名", "Artist name"),
        ),
    }
}

/// The advance of a heading in MiSans, close enough to centre a rolling word.
fn span(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| {
            if c as u32 >= 0x2e80 {
                1.
            } else if c == ' ' {
                0.27
            } else if c.is_ascii_uppercase() {
                0.66
            } else {
                0.57
            }
        })
        .sum::<f32>()
        * size
}

// Keep all cues in sync, including when another tab is picked mid-transition.
struct KindMotion {
    weights: [f32; 4],
    tint: Hsla,
}

impl KindMotion {
    fn sample(active: StreamingSearchKind, p: Paper, mo: &Mo, w: &mut Window, cx: &mut App) -> Self {
        let mut total = 0.;
        let mut tint = p.selected;
        let kinds = StreamingSearchKind::all();
        let weights = std::array::from_fn(|i| {
            let kind = kinds[i];
            let target = if active == kind { 1. } else { 0. };
            let weight = glide(format!("search-echo-kind-{kind:?}"), target, 0.27, mo, w, cx);
            if weight > 0. {
                total += weight;
                tint = mix(tint, accent(kind, p), weight / total);
            }
            weight
        });
        Self { weights, tint }
    }
}

/// Rings that leave the search button when something happens: a keystroke, focus, a search
/// starting or a kind changing. Each ring lives for `PING_SECS`, so frames stop with them.
struct Sonar {
    pings: Vec<Instant>,
    query: String,
    focused: bool,
    loading: bool,
    over: bool,
    kind: StreamingSearchKind,
}

impl Sonar {
    fn ping(&mut self, force: bool) {
        if force
            || self
                .pings
                .last()
                .is_none_or(|t| t.elapsed().as_secs_f32() > 0.14)
        {
            self.pings.push(Instant::now());
            if self.pings.len() > 5 {
                self.pings.remove(0);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn header(
    input: BohrInput,
    search: gpui::FocusHandle,
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    width: f32,
    picker: Option<AnyElement>,
    player_top: Option<f32>,
    w: &mut Window,
    cx: &mut App,
) -> (Div, Option<Div>, Option<AnyElement>) {
    let locale = ActiveLocaleState::current(cx);
    let ink = Ink::of(p);
    let mo = Mo::entrance("search-layout", motion_on(w, cx), w, cx);
    let detail = model.search_status.detail.is_some();
    let empty = model.search_query.trim().is_empty();
    let spread = glide(
        "search-spread",
        if empty && !detail { 1. } else { 0. },
        0.31,
        &mo,
        w,
        cx,
    );
    let focused = search.is_focused(w);
    let focus = glide("search-echo-focus", if focused { 1. } else { 0. }, 0.24, &mo, w, cx);
    let typed = glide("search-echo-typed", if empty { 0. } else { 1. }, 0.26, &mo, w, cx);
    let (over, hv) = hover("search-echo-button-hover", &mo, w, cx);
    let kind = model.search_kind;
    let transition = KindMotion::sample(kind, p, &mo, w, cx);
    let tint = transition.tint;
    let on = on_color(tint);
    let (_, hint) = prompt(kind, locale);
    let narrow = width < 600.;
    let small = narrow || mo.vh < 620.;
    let title_size: f32 = twilight_ui::nova::title(if small { 34. } else { 50. });
    let line = (title_size * 1.2).round();
    let title_gap = line + if small { 18. } else { 26. };
    // Balance the empty view between the title bar and the persistent player, not the screen edges.
    let field_top = (mo.vh * 0.36 - 84.).max(title_gap + 8.) * spread;
    let inset = ((width - DESK_WIDTH) * 0.5).max(0.) * spread;
    let compact = if narrow || detail { width } else { width - 150. }.min(640.);
    let field_width = compact + (width.min(DESK_WIDTH) - compact) * spread;
    let height = 46. + (if small { 8. } else { 12. }) * spread;
    let button_size = height - 12.;

    let loading = model.search_loading || model.search_status.busy;
    let sonar = w.use_keyed_state("search-echo-sonar", cx, |_, _| Sonar {
        pings: Vec::new(),
        query: model.search_query.clone(),
        focused,
        loading,
        over: false,
        kind,
    });
    let hot = hv > 0.5;
    let ages: Vec<f32> = sonar.update(cx, |s, _| {
        let mut fire = false;
        if s.query != model.search_query {
            fire |= !empty && model.search_query.len() > s.query.len();
            s.query = model.search_query.clone();
        }
        fire |= focused && !s.focused;
        fire |= loading && !s.loading;
        fire |= hot && !s.over;
        fire |= kind != s.kind;
        (s.focused, s.loading, s.over, s.kind) = (focused, loading, hot, kind);
        if fire {
            s.ping(false);
        }
        s.pings.retain(|t| t.elapsed().as_secs_f32() < PING_SECS);
        s.pings.iter().map(|t| t.elapsed().as_secs_f32()).collect()
    });
    let ages = if mo.on { ages } else { Vec::new() };
    if !ages.is_empty() {
        mo.want.set(true);
    }

    let input = input
        .w_full()
        .h(px(height - 2.))
        .pl(px(8.))
        .pr(px(8.))
        .font_size(15. + 2. * spread)
        .placeholder(hint)
        .border_0()
        .bg(Hsla::transparent_black())
        .shadow(vec![]);
    let query = model.search_query.clone();
    let submit = bus.clone();
    let clicked = sonar.clone();
    let button_focus = make_focus_handle("search-echo-submit", w, cx)
        .tab_index(0)
        .tab_stop(true);
    let icon = div()
        .relative()
        .size(px(22.))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(1. - typed)
                .child(prime_icon("search", px(16. + 3. * spread), on)),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(typed)
                .child(posed(
                    arrow(on, 1.8).w(px(15.)).h(px(12.)),
                    1.,
                    -5. * (1. - typed) + 2. * hv,
                    0.,
                )),
        );
    let button = audited("search-echo-submit".into())
        .role(gpui::Role::Button)
        .aria_label(l(locale, "搜索", "Search"))
        .track_focus(&button_focus)
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(button_size))
        .rounded_full()
        .cursor_pointer()
        .bg(mix(tint, ink.ink, 0.14 * hv))
        .focus_visible(move |s| s.shadow(ring(tint)))
        .active(move |s| s.bg(mix(tint, ink.ink, 0.3)))
        .on_hover(track_hover(&over))
        .on_click(move |_, w, cx| {
            w.focus(&search, cx);
            clicked.update(cx, |s, _| s.ping(true));
            if !empty {
                submit.emit(&StreamingAction::SubmitSearch(query.clone()));
            }
            w.refresh();
            cx.stop_propagation();
        })
        .child(icon);
    let spot = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let seen = spot.clone();
    let button = div()
        .flex_shrink_0()
        .on_children_prepainted(move |b, _, _| seen.set(b.first().copied()))
        .child(posed(button, 1. + 0.06 * hv, 0., 0.));

    // The kind's mark leads the field and crossfades with the tabs.
    let mut marks = div()
        .relative()
        .flex_shrink_0()
        .size(px(height - 18.))
        .ml(px(10.));
    for (i, k) in StreamingSearchKind::all().into_iter().enumerate() {
        let weight = transition.weights[i];
        if weight > 0.01 {
            marks = marks.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(weight)
                    .child(posed(glyph(i, accent(k, p), 12.), 0.55 + 0.45 * weight, 0., 0.)),
            );
        }
    }
    let field_bg = mix(ink.field, ink.lift, focus);
    let hover_bg = mix(field_bg, ink.lift, 0.6);
    let field = div()
        .relative()
        .flex()
        .items_center()
        .w(px(field_width))
        .h(px(height))
        .mr(px(inset))
        .pr(px(6.))
        .min_w_0()
        .rounded_full()
        .border_1()
        .border_color(mix(ink.hair, tint.opacity(0.72), focus))
        .bg(field_bg)
        .hover(move |s| s.bg(hover_bg))
        .shadow(vec![
            BoxShadow {
                color: tint.opacity(0.13 * focus),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(4. * focus),
                inset: false,
            },
            BoxShadow {
                color: gpui::black().opacity((if p.dark { 0.3 } else { 0.07 }) * focus),
                offset: point(px(0.), px(10.)),
                blur_radius: px(30.),
                spread_radius: px(0.),
                inset: false,
            },
        ])
        .child(marks)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .on_children_prepainted(record_input)
                .child(input),
        )
        .child(button);

    let reach = 64. + 40. * spread;
    let ring_ages = ages.clone();
    let rings = canvas(
        |_, _, _| (),
        move |_, _, w, _| {
            let Some(b) = spot.get() else { return };
            let c = b.center();
            let (x, y) = (c.x.as_f32(), c.y.as_f32());
            let r0 = b.size.width.as_f32() / 2.;
            for age in &ring_ages {
                let t = (age / PING_SECS).clamp(0., 1.);
                let r = r0 + 2. + reach * quart(t);
                let alpha = (1. - t).powf(1.6) * 0.55;
                stroke_line(w, (0., 0.), &circle_pts(x, y, r, 120), true, 1.5, tint.opacity(alpha));
            }
        },
    )
    .absolute()
    .inset_0();

    let mut head = div()
        .relative()
        .w_full()
        .flex_shrink_0()
        .flex()
        .justify_end()
        .pt(px(field_top))
        .child(rings);
    if spread > 0.6 {
        let b = mo.beat(Some(mo.enter));
        let lead_k = b.out(0., 0.7);
        let word_k = b.out(0.08, 0.8);
        let lead = l(locale, if width < 410. { "想听" } else { "今天想听" }, "Find");
        let words_width = glide(
            "search-echo-title-width",
            span(prompt(kind, locale).0, title_size),
            0.34,
            &mo,
            w,
            cx,
        );
        let mut words = div()
            .relative()
            .flex_shrink_0()
            .w(px(words_width))
            .h(px(line))
            .when(locale.is_en(), |d| d.ml(px(title_size * 0.27)));
        for (choice, weight) in StreamingSearchKind::all().into_iter().zip(transition.weights) {
            if weight > 0.01 {
                let dir = if choice == kind { 1. } else { -1. };
                words = words.child(translated_target(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .whitespace_nowrap()
                        .text_color(accent(choice, p))
                        .child(prompt(choice, locale).0),
                    point(px(0.), px((1. - weight) * line * 0.42 * dir)),
                    weight.powf(1.5),
                ));
            }
        }
        head = head.child(
            div()
                .absolute()
                .left(px(inset))
                .right(px(inset))
                .top(px(field_top - title_gap))
                .id("search-echo-title")
                .role(gpui::Role::Heading)
                .aria_label(format!(
                    "{lead}{}{}",
                    if locale.is_en() { " " } else { "" },
                    prompt(kind, locale).0
                ))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .font_family(twilight_ui::nova::hei())
                .text_size(px(title_size))
                .line_height(px(line))
                .font_weight(twilight_ui::nova::weight(FontWeight::EXTRA_BOLD))
                .text_color(ink.ink)
                .opacity(((spread - 0.6) / 0.4).clamp(0., 1.))
                .child(translated_target(
                    div().child(lead),
                    point(px(0.), px(14. * (1. - lead_k))),
                    lead_k,
                ))
                .child(translated_target(
                    words,
                    point(px(0.), px(18. * (1. - word_k))),
                    word_k,
                )),
        );
    } else if !narrow && !detail && spread < 0.35 {
        head = head.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h(px(46.))
                .flex()
                .items_center()
                .gap(px(12.))
                .opacity(1. - spread / 0.35)
                .child(
                    hei(twilight_ui::nova::title(32.), FontWeight::EXTRA_BOLD)
                        .line_height(px(twilight_ui::nova::text(twilight_ui::nova::title(44.))))
                        .text_color(ink.ink)
                        .child(l(locale, "搜索", "Search")),
                )
                .child(glyph(kind_index(kind), tint, 11.)),
        );
    }
    let filters = picker.map(|picker| {
        tabs(model, bus, p, width - inset * 2., picker, &transition, &mo, w, cx)
    });
    let scene = (!detail && spread > 0.01).then(|| {
        horizon(ages, transition.weights, tint, ink, spread, player_top, &mo, w, cx)
    });
    mo.schedule(w);
    (head.child(field), filters, scene)
}

fn record_input(b: Vec<gpui::Bounds<Pixels>>, _: &mut Window, cx: &mut App) {
    twilight_ui::audit::record("native-search-input".into(), b, cx);
}

// ---------------------------------------------------------------------------------------------
// Horizon
// ---------------------------------------------------------------------------------------------

// Envelopes for the halftone skyline, by distance from the sun (0 at the centre, 1 at the edge).
fn wave(d: f32) -> f32 {
    let n = ((d * 37.).sin() * (d * 11. + 0.6).cos()).abs();
    (1. - d).powf(0.7) * (0.35 + 0.65 * n)
}
fn twin(d: f32, sun: f32) -> f32 {
    let c = (sun + 0.28).min(0.75);
    (-((d - c) / 0.13).powi(2)).exp()
}
fn hills(d: f32) -> f32 {
    (0.5 + 0.5 * (3. * PI * d).cos()) * (1. - d).powf(0.5)
}
fn spire(d: f32, sun: f32) -> f32 {
    (-((d - (sun + 0.06)) / 0.045).powi(2)).exp() + 0.16 * (1. - d)
}

/// A pale sun rising over a halftone skyline. The skyline takes a different shape for each
/// kind and morphs with the tabs; sonar rings roll across it as a bright wave.
#[allow(clippy::too_many_arguments)]
fn horizon(
    ages: Vec<f32>,
    weights: [f32; 4],
    tint: Hsla,
    ink: Ink,
    spread: f32,
    player_top: Option<f32>,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = run("search-echo-horizon", 0, w, cx);
    let b = mo.beat(Some(t));
    let sun_k = b.out(0.1, 1.4);
    let line_k = b.out(0.05, 1.0);
    let _ = b.lin(0., 1.3);
    let t = b.t.unwrap_or(0.);
    let sun = mix(ink.page, tint, if ink.dark { 0.2 } else { 0.13 });
    let quiet_color = tint.opacity(if ink.dark { 0.36 } else { 0.28 });
    let hair = ink.hair;
    let fade = ((spread - 0.3) / 0.7).clamp(0., 1.);
    canvas(
        |_, _, _| (),
        move |bd, _, w, _| {
            if fade <= 0.01 {
                return;
            }
            let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
            let (ww, hh) = (bd.size.width.as_f32(), bd.size.height.as_f32());
            let mut base = hh - 6.;
            if let Some(top) = player_top {
                base = base.min(top - 26. - o.1);
            }
            if base < 120. || ww < 240. {
                return;
            }
            let mid = ww / 2.;
            let r = (base * 0.5).min(ww * 0.15).clamp(40., 160.);
            let cy = base + r * 0.06 + (1. - sun_k) * r * 1.05;
            let disc: Pts = arc_pts(mid, cy, r, PI, TAU)
                .into_iter()
                .map(|(x, y)| (x, y.min(base)))
                .collect();
            fill_polys(w, o, &[disc], sun.opacity(fade));
            let half = ww * 0.46 * line_k;
            stroke_line(w, o, &[(mid - half, base + 0.5), (mid + half, base + 0.5)], false, 1., hair.opacity(fade));

            // The skyline is ornament; the sun and the baseline stay without it.
            if !twilight_ui::nova::halftone() {
                return;
            }
            let pitch = twilight_ui::nova::pitch(13.);
            let reach = ww * 0.46;
            let tall = (base * 0.55).min(150.);
            let sun_d = r / reach;
            let n = (reach / pitch).floor() as i32;
            let (mut quiet, mut bright) = (Vec::new(), Vec::new());
            for c in -n..=n {
                let x = mid + c as f32 * pitch;
                let d = (c.abs() as f32 * pitch / reach).min(1.);
                let env = weights[0] * wave(d)
                    + weights[1] * twin(d, sun_d)
                    + weights[2] * hills(d)
                    + weights[3] * spire(d, sun_d);
                let grow = back(((t - 0.15 - d * 0.25) / 0.55).clamp(0., 1.));
                let (mut bump, mut heat) = (0_f32, 0_f32);
                for age in &ages {
                    let front = age * reach / 1.15;
                    let e = (-(((x - mid).abs() - front) / 26.).powi(2)).exp() * (1. - age / PING_SECS).max(0.);
                    bump += e;
                    heat = heat.max(e);
                }
                let h = env * tall * grow + bump * 30.;
                let count = (h / pitch).floor().max(0.) as usize;
                for j in 0..count {
                    let y = base - 8. - j as f32 * pitch;
                    if ((x - mid).powi(2) + (y - cy).powi(2)).sqrt() < r + 8. {
                        continue;
                    }
                    let f = 1. - j as f32 / (count as f32 + 1.);
                    let poly = circle_pts(x, y, twilight_ui::nova::dot(2.7 * f.powf(0.6)), 14);
                    if heat > 0.45 && j + 4 >= count {
                        bright.push(poly);
                    } else {
                        quiet.push(poly);
                    }
                }
            }
            fill_polys(w, o, &quiet, quiet_color.opacity(fade));
            fill_polys(w, o, &bright, tint.opacity(fade));
        },
    )
    .w_full()
    .flex_1()
    .min_h(px(0.))
    .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------------------------

struct Puck {
    from: (f32, f32),
    to: (f32, f32),
    at: Instant,
}

/// The tab marker moves like a drop: its leading edge leaves first and the trailing edge
/// catches up, so it stretches across the gap and settles.
fn puck(target: (f32, f32), mo: &Mo, w: &mut Window, cx: &mut App) -> (f32, f32) {
    let state = w.use_keyed_state("search-echo-puck", cx, |_, _| Puck {
        from: target,
        to: target,
        at: Instant::now(),
    });
    let on = mo.on;
    let (value, moving) = state.update(cx, |s, _| {
        let sample = |s: &Puck| {
            let t = s.at.elapsed().as_secs_f32();
            let (lead, tail) = (quart(t / 0.26), cubic_io(t / 0.46));
            let (kl, kr) = if s.to.0 > s.from.0 { (tail, lead) } else { (lead, tail) };
            (
                s.from.0 + (s.to.0 - s.from.0) * kl,
                s.from.1 + (s.to.1 - s.from.1) * kr,
            )
        };
        if (s.to.0 - target.0).abs() > 0.01 || (s.to.1 - target.1).abs() > 0.01 {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < 0.46 && s.from != s.to)
    });
    if moving {
        mo.want.set(true);
    }
    value
}

#[allow(clippy::too_many_arguments)]
fn tabs(
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    width: f32,
    picker: AnyElement,
    transition: &KindMotion,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let locale = ActiveLocaleState::current(cx);
    let ink = Ink::of(p);
    let step = if locale.is_en() {
        104.
    } else if width < 484. {
        68.
    } else {
        86.
    };
    let active = kind_index(model.search_kind) as f32;
    let (left, right) = puck((4. + step * active, 4. + step * (active + 1.)), mo, w, cx);
    let mut group = div()
        .relative()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(px(44.))
        .p(px(4.))
        .rounded_full()
        .bg(ink.field)
        .child(
            div()
                .absolute()
                .top(px(4.))
                .bottom(px(4.))
                .left(px(left))
                .w(px((right - left).max(0.)))
                .rounded_full()
                .bg(transition.tint),
        );
    for (i, kind) in StreamingSearchKind::all().into_iter().enumerate() {
        let selected = model.search_kind == kind;
        let available = &model.search_status.available_kinds;
        let enabled = available.is_empty() || available.contains(&kind);
        let label = if kind == StreamingSearchKind::Songs {
            l(locale, "单曲", "Songs")
        } else {
            kind.label_for(locale)
        };
        let (state, hv) = hover(format!("search-echo-tab-{kind:?}"), mo, w, cx);
        let color = accent(kind, p);
        let on = on_color(color);
        let weight = transition.weights[i];
        group = group.child(
            control(
                format!("native-search-kind-{kind:?}"),
                enabled,
                StreamingAction::SetSearchKind(kind),
                bus,
                w,
                cx,
            )
            .role(gpui::Role::Button)
            .aria_selected(selected)
            .aria_label(label)
            .relative()
            .h(px(36.))
            .w(px(step))
            .gap(px(7.))
            .rounded_full()
            .text_size(px(14.5))
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(mix(mix(ink.soft, ink.ink, hv), on, weight))
            .focus_visible(move |s| s.shadow(ring(color)))
            .on_hover(track_hover(&state))
            .child(posed(
                glyph(i, mix(color, on, weight), 10.),
                1. + 0.15 * hv * (1. - weight),
                0.,
                -2. * hv * (1. - weight),
            ))
            .child(label),
        );
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .w_full()
        .max_w(px(width))
        .mx_auto()
        .gap(px(10.))
        .mt(px(twilight_ui::nova::space(18.)))
        .mb(px(twilight_ui::nova::space(16.)))
        .child(group)
        .child(picker)
}

// ---------------------------------------------------------------------------------------------
// Source picker
// ---------------------------------------------------------------------------------------------

/// Restyles the source trigger as a field-toned pill. Returns the ink for its marks and how far
/// the menu is open.
pub(super) fn source_trigger(
    trigger: Stateful<Div>,
    open: bool,
    model: &StreamingPageModel,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, Hsla, f32) {
    let ink = Ink::of(p);
    let tn = page_tone(model, p);
    let mo = Mo::entrance("search-echo-source", motion_on(w, cx), w, cx);
    let k = glide("search-echo-source-open", if open { 1. } else { 0. }, 0.28, &mo, w, cx);
    let (over, hv) = hover("search-echo-source-hover", &mo, w, cx);
    let tint = mix(mix(ink.soft, ink.ink, hv), tn.accent, k);
    mo.schedule(w);
    let trigger = trigger
        .h(px(44.))
        .px(px(16.))
        .gap(px(8.))
        .rounded_full()
        .border_color(Hsla::transparent_black())
        .bg(mix(mix(ink.field, ink.lift, hv * 0.7), tn.solid, k))
        .shadow(vec![])
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tint)
        .focus_visible(move |s| s.shadow(ring(tn.accent)))
        .on_hover(track_hover(&over));
    (trigger, tint, k)
}

pub(super) fn chevron(color: Hsla, k: f32) -> AnyElement {
    chevron_mark(color, 12., k, 1.6).into_any_element()
}

pub(super) fn source_menu(menu: Stateful<Div>, p: Paper) -> Stateful<Div> {
    let ink = Ink::of(p);
    menu.min_w(px(208.))
        .p(px(6.))
        .gap(px(2.))
        .rounded(twilight_ui::nova::rad(22.))
        .border_color(ink.hair)
        .bg(ink.lift)
        .shadow(vec![
            BoxShadow {
                color: gpui::black().opacity(if p.dark { 0.42 } else { 0.1 }),
                offset: point(px(0.), px(18.)),
                blur_radius: px(44.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: gpui::black().opacity(if p.dark { 0.24 } else { 0.05 }),
                offset: point(px(0.), px(2.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            },
        ])
}

fn menu_clock(w: &mut Window, cx: &mut App) -> Beat {
    let mo = Mo::entrance("search-echo-source", motion_on(w, cx), w, cx);
    let t = run("search-echo-source-menu", 0, w, cx);
    let beat = mo.beat(Some(t));
    // A short entrance; the menu's own frames end with it.
    if mo.on && t < 0.8 {
        w.request_animation_frame();
    }
    beat
}

/// The menu unfolds from the trigger's corner.
pub(super) fn menu_pose(menu: Stateful<Div>, w: &mut Window, cx: &mut App) -> AnyElement {
    let k = menu_clock(w, cx).out(0., 0.34);
    posed_at(menu.opacity(k), 0.94 + 0.06 * k, 0., -8. * (1. - k), (1., 0.))
}

pub(super) fn source_option(
    option: Stateful<Div>,
    selected: bool,
    model: &StreamingPageModel,
    p: Paper,
) -> (Stateful<Div>, Hsla) {
    let ink = Ink::of(p);
    let tn = page_tone(model, p);
    let hover_bg = if selected { tn.solid } else { ink.field };
    let option = option
        .h(px(40.))
        .px(px(12.))
        .gap(px(10.))
        .rounded(twilight_ui::nova::rad(16.))
        .bg(if selected {
            tn.wash
        } else {
            Hsla::transparent_black()
        })
        .text_size(px(14.))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if selected { tn.accent } else { ink.ink })
        .hover(move |s| s.bg(hover_bg))
        .focus_visible(move |s| s.shadow(ring(tn.accent)));
    (option, if selected { tn.accent } else { ink.soft })
}

pub(super) fn option_rise(option: Stateful<Div>, i: usize, w: &mut Window, cx: &mut App) -> AnyElement {
    let k = menu_clock(w, cx).out(0.05 + i as f32 * 0.035, 0.4);
    translated_target(option, point(px(0.), px(6. * (1. - k))), k).into_any_element()
}

pub(super) fn tick(color: Hsla, w: &mut Window, cx: &mut App) -> AnyElement {
    let k = menu_clock(w, cx).out(0.16, 0.5);
    tick_mark(color, 14., k, 1.8).into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Quiet states
// ---------------------------------------------------------------------------------------------

/// A centred note for errors and empty results. Four flat marks pop in; when nothing matched,
/// the mark of the kind that was searched is left as a dashed outline.
#[allow(clippy::too_many_arguments)]
pub(super) fn blank(
    title: &str,
    hint: &str,
    error: bool,
    action: Option<AnyElement>,
    model: &StreamingPageModel,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let ink = Ink::of(p);
    let mo = Mo::entrance(
        if error { "search-echo-failed" } else { "search-echo-nothing" },
        motion_on(w, cx),
        w,
        cx,
    );
    let b = mo.beat(Some(mo.enter));
    let kind = model
        .search_status
        .detail
        .as_ref()
        .map_or(model.search_kind, |d| d.kind);
    let missing = kind_index(kind);
    let danger = hex(if p.dark { 0xff8f7d } else { 0xc2412b });
    let mut marks = div().flex().items_end().gap(px(12.)).h(px(28.));
    for (i, k) in StreamingSearchKind::all().into_iter().enumerate() {
        let pop = back(b.lin(0.05 + i as f32 * 0.08, 0.55));
        let shape = if error {
            glyph(i, if i == 0 { danger } else { ink.mute.opacity(0.45) }, 22.).into_any_element()
        } else if i == missing {
            hollow(accent(k, p), 22.).into_any_element()
        } else {
            glyph(i, accent(k, p), 22.).into_any_element()
        };
        marks = marks.child(posed(
            div().size(px(22.)).child(shape),
            pop.max(0.01),
            0.,
            10. * (1. - pop.min(1.)),
        ));
    }
    let note = div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(56.))
        .pb(px(40.))
        .child(marks)
        .child(rise(
            hei(twilight_ui::nova::title(22.), FontWeight::BOLD)
                .mt(px(26.))
                .text_color(ink.ink)
                .child(title.to_owned()),
            b.out(0.3, 0.8),
            12.,
        ))
        .child(rise(
            hei(14., FontWeight::NORMAL)
                .mt(px(6.))
                .max_w(px(460.))
                .text_center()
                .text_color(ink.mute)
                .child(hint.to_owned()),
            b.out(0.38, 0.8),
            12.,
        ))
        .when_some(action, |d, a| {
            d.child(rise(div().mt(px(22.)).child(a), b.out(0.46, 0.8), 12.))
        });
    mo.schedule(w);
    note
}

/// Three dots breathing while a search runs, with a way out.
pub(super) fn pending(
    locale: UiLocale,
    busy: bool,
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let ink = Ink::of(p);
    let tint = page_tone(model, p).accent;
    let mo = Mo::entrance("search-echo-pending", motion_on(w, cx), w, cx);
    // Only while a search is in flight; the row leaves with it.
    mo.want.set(true);
    let mut dots = div().flex().items_center().gap(px(6.)).h(px(20.));
    for i in 0..3 {
        let s = if mo.on {
            (mo.clock * 5.4 - i as f32 * 0.7).sin().max(0.)
        } else {
            0.5
        };
        dots = dots.child(posed(
            div().size(px(7.)).rounded_full().bg(tint.opacity(0.4 + 0.6 * s)),
            1.,
            0.,
            -5. * s,
        ));
    }
    let row = div()
        .flex()
        .items_center()
        .gap(px(16.))
        .py(px(8.))
        .flex_shrink_0()
        .child(dots)
        .child(
            hei(14., FontWeight::MEDIUM)
                .text_color(ink.soft)
                .child(if busy {
                    l(locale, "正在处理…", "Processing…")
                } else {
                    l(locale, "正在搜索…", "Searching…")
                }),
        )
        .child(button(
            "search-cancel",
            l(locale, "取消", "Cancel"),
            false,
            true,
            StreamingAction::CancelSearch,
            Some(Mark::Stop),
            tint,
            p,
            bus,
            w,
            cx,
        ));
    mo.schedule(w);
    row
}

pub(super) fn pager(
    locale: UiLocale,
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let ink = Ink::of(p);
    let tint = page_tone(model, p).accent;
    let status = &model.search_status;
    let pending = status.busy || model.search_loading;
    let (lead, rest) = if status.detail.is_none() {
        (
            (status.offset / 30 + 1).to_string(),
            format!(" / {}", model.search_total.div_ceil(30).max(1)),
        )
    } else {
        let range = format!(
            "{} – {}",
            status.display_offset + 1,
            status.display_offset + model.search_tracks.len()
        );
        if status.total_unknown {
            (range, l(locale, " · 总量未知", " · Total unknown").to_owned())
        } else {
            (range, format!(" / {}", model.search_total))
        }
    };
    let caption = div()
        .min_w(px(84.))
        .flex()
        .items_end()
        .justify_center()
        .child(figure(15., FontWeight::BOLD).text_color(ink.ink).child(lead))
        .child(figure(13., FontWeight::MEDIUM).font_family(twilight_ui::nova::hei()).text_color(ink.mute).child(rest));
    let previous = button(
        "search-previous",
        l(locale, "上一页", "Previous"),
        false,
        !pending && status.offset > 0,
        StreamingAction::PreviousSearchPage,
        Some(Mark::Prev),
        tint,
        p,
        bus,
        w,
        cx,
    );
    let next = button(
        "search-next",
        l(locale, "下一页", "Next"),
        false,
        !pending && model.search_has_more,
        StreamingAction::LoadMoreSearch,
        Some(Mark::Next),
        tint,
        p,
        bus,
        w,
        cx,
    );
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .pt(px(10.))
        .pb(px(6.))
        .child(previous)
        .child(caption)
        .child(next)
}

// ---------------------------------------------------------------------------------------------
// Opened collection
// ---------------------------------------------------------------------------------------------

/// The head of an opened album, artist or playlist: a flat print in the kind's colour with the
/// artwork, a rising sun, a halftone band, counting figures and a play pill.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage(
    locale: UiLocale,
    item: &StreamingCollectionItem,
    model: &StreamingPageModel,
    bus: &StreamingActions,
    viewport: f32,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ink = Ink::of(p);
    let a = accent(item.kind, p);
    let tn = tone(a, p);
    let mo = Mo::entrance(format!("search-echo-stage-{}", item.key), motion_on(w, cx), w, cx);
    let b = mo.beat(Some(mo.enter));
    let small = viewport <= 640.;
    let edge = twilight_ui::nova::tile(if small {
        112.
    } else if viewport <= 920. {
        148.
    } else {
        176.
    });
    let pad = if small { 20. } else { 28. };
    let album = item.kind == StreamingSearchKind::Albums;
    let artist = item.kind == StreamingSearchKind::Artists;
    let label = match item.kind {
        StreamingSearchKind::Albums => l(locale, "专辑", "Album"),
        StreamingSearchKind::Artists => l(locale, "歌手", "Artist"),
        _ => l(locale, "歌单", "Playlist"),
    };

    let tracks = &model.search_tracks;
    let loading = model.search_loading || model.search_status.busy;
    // For cursor-based playlists the number already traversed is not a total.
    let total = if model.search_status.total_unknown {
        None
    } else if !loading && model.search_error.is_none() {
        Some(model.search_total)
    } else {
        item.count
    };
    let complete = !loading
        && model.search_error.is_none()
        && !model.search_has_more
        && model.search_status.display_offset == 0
        && !tracks.is_empty();
    let mut figures: Vec<(f32, &str)> = Vec::new();
    if let Some(n) = total {
        figures.push((n as f32, l(locale, "首歌曲", "tracks")));
    }
    if complete {
        let seconds: f64 = tracks.iter().map(|t| t.duration_sec.max(0.)).sum();
        if seconds >= 60. {
            figures.push(((seconds / 60.).round() as f32, l(locale, "分钟", "min")));
        }
        if artist {
            let albums: std::collections::BTreeSet<&str> = tracks
                .iter()
                .map(|t| t.album.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            if !albums.is_empty() {
                figures.push((albums.len() as f32, l(locale, "张专辑", "albums")));
            }
        } else {
            let artists: std::collections::BTreeSet<&str> = tracks
                .iter()
                .map(|t| t.artist.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            if artists.len() > 1 {
                figures.push((artists.len() as f32, l(locale, "位歌手", "artists")));
            }
        }
    }

    let sun_k = b.out(0.1, 1.3);
    let sweep = b.out(0.2, 1.4);
    let sun = mix(ink.page, a, if p.dark { 0.2 } else { 0.15 });
    let speckle = a.opacity(if p.dark { 0.3 } else { 0.22 });
    let orbit = a.opacity(0.18);
    let backdrop = canvas(
        |_, _, _| (),
        move |bd, _, w, _| {
            let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
            let (ww, hh) = (bd.size.width.as_f32(), bd.size.height.as_f32());
            // Kept clear of the rounded corners, so the stage's square clip never shows.
            let r = (hh * 0.6).min(ww * 0.18 - 28.).max(36.);
            let c = (ww * 0.82, hh + r * 0.16 + (1. - sun_k) * r * 1.1);
            let body: Pts = circle_pts(c.0, c.1, r, 160)
                .into_iter()
                .map(|(x, y)| (x, y.min(hh)))
                .collect();
            fill_polys(w, o, &[body], sun);
            for (n, f) in [1.34_f32, 1.7].into_iter().enumerate() {
                ring_clipped(
                    w,
                    o,
                    c,
                    r * f,
                    1.,
                    orbit.opacity(1. - n as f32 * 0.45),
                    &|x, y| y < hh - 0.5 && clear_of_corners(x, y, 0.5, ww, hh, 28.),
                );
            }
            // The halftone band is ornament under the title; the sun and its orbits stay.
            if !twilight_ui::nova::halftone() {
                return;
            }
            let pitch = twilight_ui::nova::pitch(11.);
            let rows = ((55. / pitch).round() as usize).max(1);
            let x0 = ww * 0.28;
            let mut polys = Vec::new();
            for row in 0..rows {
                let y = hh - 9. - row as f32 * pitch;
                let mut x = x0;
                while x < ww - 6. {
                    let u = (x - x0) / (ww - x0);
                    let gate = ((sweep * 1.25 - u) * 5.).clamp(0., 1.);
                    let rr = twilight_ui::nova::dot(2.4 * u.powf(1.1) * (1. - (row as f32 * pitch / 11.) * 0.17) * gate);
                    let inside = ((x - c.0).powi(2) + (y - c.1).powi(2)).sqrt() < r + 5.;
                    if rr > 0.25 && !inside && clear_of_corners(x, y, rr, ww, hh, 28.) {
                        polys.push(circle_pts(x, y, rr, 12));
                    }
                    x += pitch;
                }
            }
            fill_polys(w, o, &polys, speckle);
        },
    )
    .absolute()
    .inset_0();

    let pop = back(b.lin(0.06, 0.7));
    let shown = b.out(0., 0.45);
    let slide = b.out(0.32, 1.2);
    let art_width = if album {
        edge * 1.36
    } else if artist {
        edge
    } else {
        edge + 34.
    };
    let mut art = div().relative().w(px(art_width)).h(px(edge)).flex_shrink_0();
    if album {
        let label_tones = (a, mix(a, tn.on, 0.35));
        let (body, hole) = (vinyl_body(p.dark), tn.paper);
        art = art.child(
            canvas(
                |_, _, _| (),
                move |bd, _, w, _| {
                    let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
                    let c = (edge * 0.5 + edge * 0.36 * slide, edge * 0.5);
                    vinyl(w, o, c, edge * 0.47, -1.4 + 2.6 * slide, body, label_tones, hole);
                },
            )
            .absolute()
            .inset_0(),
        );
    } else if artist {
        let draw = b.out(0.3, 1.4);
        art = art.child(
            canvas(
                |_, _, _| (),
                move |bd, _, w, _| {
                    let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
                    let (c, r) = (edge / 2., edge / 2. - 1.6);
                    if draw > 0.01 {
                        let a0 = -PI / 2.;
                        let a1 = a0 + TAU * draw;
                        stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 2.4, a);
                        dot(w, o, (c + r * a1.cos(), c + r * a1.sin()), 4.2, a);
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
    } else {
        let near = mix(ink.page, a, if p.dark { 0.34 } else { 0.26 });
        let far = mix(ink.page, a, if p.dark { 0.2 } else { 0.15 });
        art = art
            .child(
                div()
                    .absolute()
                    .left(px(edge * 0.2 + 32. * slide))
                    .top(px(edge * 0.1))
                    .size(px(edge * 0.8))
                    .rounded(twilight_ui::nova::rad(14.))
                    .bg(far),
            )
            .child(
                div()
                    .absolute()
                    .left(px(edge * 0.1 + 16. * slide))
                    .top(px(edge * 0.05))
                    .size(px(edge * 0.9))
                    .rounded(twilight_ui::nova::rad(14.))
                    .bg(near),
            );
    }
    let face = if artist { edge * 0.86 } else { edge };
    art = art.child(
        div()
            .absolute()
            .left(px((edge - face) / 2.))
            .top(px((edge - face) / 2.))
            .opacity(shown)
            .child(posed(
                div().size(px(face)).child(picture(
                    item.cover.as_deref(),
                    &item.title,
                    face,
                    if artist { face / 2. } else { 16. },
                    tn,
                    p.dark,
                )),
                0.9 + 0.1 * pop,
                0.,
                0.,
            )),
    );

    let title_size = twilight_ui::nova::title(if small {
        28.
    } else if viewport <= 920. {
        36.
    } else {
        44.
    });
    let figure_size = twilight_ui::nova::title(28.);
    let mut figure_row = div().flex().flex_wrap().items_end().gap(px(28.)).mt(px(4.));
    for (n, (value, unit)) in figures.iter().enumerate() {
        let count = b.out(0.22 + n as f32 * 0.07, 1.5);
        let mark_k = back(b.lin(0.24 + n as f32 * 0.07, 0.6));
        let digits = format!("{}", *value as u64).len() as f32;
        figure_row = figure_row.child(
            div()
                .flex()
                .items_end()
                .gap(px(7.))
                .child(div().pb(px(8.)).child(posed(glyph(n % 4, a, 9.), mark_k.max(0.01), 0., 0.)))
                .child(
                    figure(figure_size, FontWeight::BOLD)
                        .min_w(px(digits * twilight_ui::nova::text(figure_size) * 0.6))
                        .text_color(ink.ink)
                        .child(format!("{}", (value * count).round() as u64)),
                )
                .child(
                    hei(12.5, FontWeight::MEDIUM)
                        .pb(px(3.))
                        .text_color(ink.mute)
                        .child(*unit),
                ),
        );
    }
    let meta: Vec<&str> = [item.subtitle.as_str(), item.provider.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let first = tracks.first().map(|t| t.id.clone());
    let play = button(
        "search-detail-play",
        l(locale, "播放全部", "Play all"),
        true,
        first.is_some() && !loading,
        StreamingAction::PlayTrack {
            row: 0,
            track_id: first.unwrap_or_default(),
            context_key: "search".into(),
        },
        Some(Mark::Play),
        a,
        p,
        bus,
        w,
        cx,
    );
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(rise(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(glyph(kind_index(item.kind), a, 10.))
                .child(hei(13., FontWeight::SEMIBOLD).text_color(a).child(label)),
            b.out(0.04, 0.8),
            10.,
        ))
        .child(rise(
            hei(title_size, FontWeight::EXTRA_BOLD)
                .line_height(px((twilight_ui::nova::text(title_size) * 1.18).round()))
                .text_color(ink.ink)
                .truncate()
                .child(item.title.clone()),
            b.out(0.08, 0.9),
            22.,
        ))
        .when(!meta.is_empty(), |d| {
            d.child(rise(
                hei(13.5, FontWeight::MEDIUM)
                    .text_color(ink.soft)
                    .truncate()
                    .child(meta.join("  ·  ")),
                b.out(0.16, 0.9),
                14.,
            ))
        })
        .when(!figures.is_empty(), |d| d.child(rise(figure_row, b.out(0.22, 0.9), 12.)))
        .child(rise(
            div().flex().items_center().gap(px(10.)).mt(px(6.)).child(play),
            b.out(0.42, 0.9),
            12.,
        ));
    let body = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(pad))
        .p(px(pad))
        .when(small, |d| d.flex_col().items_start())
        .child(art)
        .child(words);
    let stage = div()
        .relative()
        .w_full()
        .flex_shrink_0()
        .mb(px(6.))
        .rounded(twilight_ui::nova::rad(28.))
        .bg(tn.paper)
        .overflow_hidden()
        .child(backdrop)
        .child(body);
    let out = rise(stage, b.out(0., 0.8), 18.);
    mo.schedule(w);
    out
}

// ---------------------------------------------------------------------------------------------
// Song rows
// ---------------------------------------------------------------------------------------------

/// Motion shared by every row of one page of results.
#[derive(Clone)]
pub(super) struct Rows {
    pub(super) mo: Mo,
    beat: Beat,
    tint: Hsla,
}

pub(super) fn rows(model: &StreamingPageModel, p: Paper, w: &mut Window, cx: &mut App) -> Rows {
    let mo = Mo::entrance("search-echo-table", motion_on(w, cx), w, cx);
    let status = &model.search_status;
    // A new query, kind, page or collection lets the rows rise again; likes and playback do not.
    let sig = signature((
        model.search_kind,
        status.offset,
        status.display_offset,
        status.detail.as_ref().map(|d| d.key.as_str()),
        model
            .search_tracks
            .iter()
            .take(3)
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        model.search_tracks.len(),
    ));
    let t = run("search-echo-rows", sig, w, cx);
    Rows {
        beat: mo.beat(Some(t)),
        mo,
        tint: page_tone(model, p).accent,
    }
}

pub(super) fn song_head(locale: UiLocale, album_width: f32, duration_width: f32, p: Paper) -> Div {
    let ink = Ink::of(p);
    div()
        .flex()
        .flex_shrink_0()
        .h(px(40.))
        .items_center()
        .border_b_1()
        .border_color(ink.hair)
        .font_family(twilight_ui::nova::hei())
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink.mute)
        .child(div().w(px(48.)).flex_shrink_0().flex().justify_center().child("#"))
        .child(div().w(px(48.)).flex_shrink_0())
        .child(div().flex_1().min_w_0().pl(px(14.)).child(l(locale, "标题", "Title")))
        .child(div().w(px(56.)).flex_shrink_0())
        .child(
            div()
                .w(px(album_width))
                .flex_shrink_0()
                .pl(px(12.))
                .child(l(locale, "专辑", "Album")),
        )
        .child(
            div()
                .w(px(duration_width))
                .flex_shrink_0()
                .pr(px(16.))
                .flex()
                .justify_end()
                .child(l(locale, "时长", "Time")),
        )
}

pub(super) struct Cells {
    pub(super) i: usize,
    pub(super) number: usize,
    pub(super) title: String,
    pub(super) cover: Option<String>,
    pub(super) duration: String,
    pub(super) active: bool,
    pub(super) selected: bool,
    pub(super) liked: bool,
    pub(super) last: bool,
    pub(super) busy: bool,
    pub(super) play: StreamingAction,
}

/// Lays out one result row on top of its shared handlers. The number turns into a play disc on
/// hover, the cover breathes, the title takes the accent and the hairline below steps aside.
#[allow(clippy::too_many_arguments)]
pub(super) fn song_row(
    row: Stateful<Div>,
    c: Cells,
    artists: Div,
    favorite: AnyElement,
    album: AnyElement,
    focus: &gpui::FocusHandle,
    widths: (f32, f32),
    motion: &Rows,
    p: Paper,
    bus: &StreamingActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ink = Ink::of(p);
    let tint = motion.tint;
    let mo = &motion.mo;
    let i = c.i;
    let (over, hv) = hover(format!("search-echo-row-{i}"), mo, w, cx);
    let sel = glide(format!("search-echo-row-sel-{i}"), if c.selected { 1. } else { 0. }, 0.26, mo, w, cx);
    let cur = glide(format!("search-echo-row-cur-{i}"), if c.active { 1. } else { 0. }, 0.4, mo, w, cx);
    let keyboard = focus.is_focused(w) && w.last_input_was_keyboard();
    let boost = if p.dark { 1.4 } else { 1. };
    let bg = tint.opacity(boost * (0.055 * hv * (1. - sel) + 0.06 * cur * (1. - sel) + 0.13 * sel));
    let on = on_color(tint);

    let slot = || div().absolute().inset_0().flex().items_center().justify_center();
    let play = c.play.clone();
    let tap = bus.clone();
    let busy = c.busy;
    let disc = div()
        .id(format!("search-play-{i}"))
        .size(px(30.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(tint)
        .when(hv > 0.01 && !busy, |d| {
            d.cursor_pointer().on_click(move |_, _, cx| {
                tap.emit(&play);
                cx.stop_propagation();
            })
        })
        .child(mark(Mark::Play, on, 11.));
    let index = div()
        .relative()
        .w(px(48.))
        .h_full()
        .flex_shrink_0()
        .child(
            slot()
                .opacity((1. - hv) * (1. - cur))
                .child(figure(13., FontWeight::MEDIUM).text_color(ink.mute).child(c.number.to_string())),
        )
        .when(cur > 0.01, |d| d.child(slot().opacity(cur * (1. - hv)).child(eq_mark(tint, cur))))
        .when(hv > 0.01, |d| d.child(slot().opacity(hv).child(posed(disc, 0.55 + 0.45 * hv, 0., 0.))));
    let cover = div().w(px(48.)).flex_shrink_0().child(posed(
        div()
            .size(px(44.))
            .child(cover_image(c.cover.as_deref(), px(44.), px(10.), p.dark)),
        1. + 0.06 * hv,
        0.,
        0.,
    ));
    let words = div()
        .flex_1()
        .min_w_0()
        .pl(px(14.))
        .pr(px(10.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            hei(14.5, if c.active { FontWeight::BOLD } else { FontWeight::SEMIBOLD })
                .line_height(px(20.))
                .text_color(mix(ink.ink, tint, hv.max(cur)))
                .truncate()
                .child(c.title),
        )
        .child(artists);
    let heart = div()
        .w(px(56.))
        .flex_shrink_0()
        .flex()
        .justify_center()
        .opacity(if c.liked { 1. } else { 0.45 + 0.55 * hv.max(sel) })
        .child(favorite);
    let album = div()
        .w(px(widths.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .pl(px(12.))
        .pr(px(12.))
        .child(album);
    let time = div()
        .w(px(widths.1))
        .flex_shrink_0()
        .flex()
        .justify_end()
        .pr(px(16.))
        .child(
            figure(13., FontWeight::MEDIUM)
                .text_color(mix(ink.mute, ink.soft, hv))
                .child(c.duration),
        );
    let row_h = twilight_ui::nova::row(64.);
    let row = row
        .relative()
        .h(px(row_h))
        .rounded(twilight_ui::nova::rad(16.))
        .bg(bg)
        .on_hover(track_hover(&over))
        .child(index)
        .child(cover)
        .child(posed(words, 1., 3. * hv, 0.))
        .child(heart)
        .child(album)
        .child(time)
        .when(sel > 0.01, |d| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(row_h / 2. - 12. * sel))
                    .w(px(3.))
                    .h(px(24. * sel))
                    .rounded_full()
                    .bg(tint),
            )
        })
        .when(!c.last, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(62.))
                    .right(px(12.))
                    .bottom(px(-2.5))
                    .h(px(1.))
                    .bg(ink.hair)
                    .opacity((1. - hv).min(1. - sel).min(1. - cur * 0.6)),
            )
        })
        .when(keyboard, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(twilight_ui::nova::rad(16.))
                    .border_2()
                    .border_color(tint.opacity(0.65)),
            )
        });
    let k = motion.beat.out(i.min(20) as f32 * 0.028, 0.6);
    translated_target(row, point(px(0.), px(16. * (1. - k))), k).into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Collection cards
// ---------------------------------------------------------------------------------------------

/// An album, playlist or artist card. Albums let their record slide out from the sleeve,
/// playlists fan their stack, and artists draw an accent ring round the portrait.
#[allow(clippy::too_many_arguments)]
pub(super) fn card(
    card: Stateful<Div>,
    item: &StreamingCollectionItem,
    i: usize,
    art: f32,
    sig: u64,
    p: Paper,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let ink = Ink::of(p);
    let a = accent(item.kind, p);
    let tn = tone(a, p);
    let mo = Mo::entrance("search-echo-shelf", motion_on(w, cx), w, cx);
    let t = run("search-echo-cards", sig, w, cx);
    let reveal = mo.beat(Some(t)).out(i.min(11) as f32 * 0.035, 0.7);
    let (over, hv) = hover(format!("search-echo-card-{i}"), &mo, w, cx);
    let hot = over.read(cx).over && !w.last_input_was_touch();
    let draw = glide(format!("search-echo-card-ring-{i}"), if hot { 1. } else { 0. }, 0.6, &mo, w, cx);
    let artist = item.kind == StreamingSearchKind::Artists;
    let album = item.kind == StreamingSearchKind::Albums;
    let source = item.cover.as_deref();

    let block = if album {
        let label_tones = (a, mix(a, tn.on, 0.35));
        let (body, hole) = (vinyl_body(p.dark), ink.page);
        div()
            .relative()
            .size(px(art))
            .flex_shrink_0()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bd, _, w, _| {
                        if hv <= 0.01 {
                            return;
                        }
                        let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
                        let c = (art * (0.5 + 0.14 * hv), art * (0.5 - 0.06 * hv));
                        vinyl(w, o, c, art * 0.46, -0.8 + 1.6 * hv, body, label_tones, hole);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(art)),
            )
            .child(posed(
                div().size(px(art)).child(picture(source, &item.title, art, 12., tn, p.dark)),
                1.,
                0.,
                -3. * hv,
            ))
    } else if artist {
        let face = art * 0.88;
        div()
            .relative()
            .size(px(art))
            .flex_shrink_0()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bd, _, w, _| {
                        if draw <= 0.01 {
                            return;
                        }
                        let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
                        let (c, r) = (art / 2., art / 2. - 1.6);
                        let a0 = -PI / 2.;
                        let a1 = a0 + TAU * cubic_io(draw);
                        stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 2.2, a);
                        dot(w, o, (c + r * a1.cos(), c + r * a1.sin()), 3.4, a);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(art)),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(posed(
                        div()
                            .size(px(face))
                            .child(picture(source, &item.title, face, face / 2., tn, p.dark)),
                        1. + 0.04 * hv,
                        0.,
                        0.,
                    )),
            )
    } else {
        let near = mix(ink.page, a, if p.dark { 0.34 } else { 0.26 });
        let far = mix(ink.page, a, if p.dark { 0.2 } else { 0.14 });
        div()
            .relative()
            .size(px(art))
            .mt(px(12.))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left(px(art * 0.14))
                    .right(px(art * 0.14))
                    .top(px(-12. - 5. * hv))
                    .h(px(art * 0.5))
                    .rounded(twilight_ui::nova::rad(12.))
                    .bg(far),
            )
            .child(
                div()
                    .absolute()
                    .left(px(art * 0.07))
                    .right(px(art * 0.07))
                    .top(px(-6. - 2.5 * hv))
                    .h(px(art * 0.5))
                    .rounded(twilight_ui::nova::rad(12.))
                    .bg(near),
            )
            .child(div().absolute().top_0().left_0().child(posed(
                div().size(px(art)).child(picture(source, &item.title, art, 12., tn, p.dark)),
                1.,
                0.,
                -hv,
            )))
    };

    let count = item.count.map(|n| {
        if locale.is_en() {
            format!("{n} {}", if artist { "songs" } else { "tracks" })
        } else {
            format!("{n} 首{}", if artist { "单曲" } else { "" })
        }
    });
    let mut meta: Vec<String> = Vec::new();
    if album {
        meta.push(if item.subtitle.is_empty() {
            l(locale, "未知艺术家", "Unknown Artist").into()
        } else {
            item.subtitle.clone()
        });
    }
    meta.extend(count);
    if !item.provider.is_empty() {
        meta.push(item.provider.clone());
    }
    let card = card
        .w_full()
        .flex_col()
        .items_start()
        .justify_start()
        .when(artist, |d| d.items_center())
        .p(px(4.))
        .border_2()
        .border_color(Hsla::transparent_black())
        .rounded(twilight_ui::nova::rad(18.))
        .focus_visible(move |s| s.border_color(a.opacity(0.6)).bg(tn.wash))
        .on_hover(track_hover(&over))
        .child(block)
        .child(
            hei(15., FontWeight::SEMIBOLD)
                .line_height(px(22.))
                .mt(px(12.))
                .w_full()
                .truncate()
                .text_color(mix(ink.ink, a, hv))
                .when(artist, |d| d.text_center())
                .child(item.title.clone()),
        )
        .child(
            hei(12.5, FontWeight::NORMAL)
                .line_height(px(18.))
                .mt(px(2.))
                .w_full()
                .truncate()
                .text_color(ink.mute)
                .when(artist, |d| d.text_center())
                .child(meta.join(" · ")),
        );
    mo.schedule(w);
    let hit = format!("search-collection-{i}-hit");
    div()
        .w_full()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(hit.clone(), b, cx))
        .child(translated_target(card, point(px(0.), px(18. * (1. - reveal))), reveal))
        .into_any_element()
}
