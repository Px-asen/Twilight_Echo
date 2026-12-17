//! The Nova console's print kit: one palette pulled from the cover, the page type, paint-time
//! poses, flat marks and the handful of controls every page of the console shares.
use crate::echo::*;
use crate::view_model::{ShellAction, ShellActions};
use gpui::{
    Anchor, AnyElement, App, BoxShadow, Bounds, Canvas, Context, Div, Element, ElementId, FontFeatures,
    FontWeight, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Render, Rgba,
    SharedString, Stateful, Window, anchored, canvas, deferred, div, point, prelude::*, px,
};
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
    time::Instant,
};
use twilight_core::AppLocale;
use twilight_ui::ActiveThemeState;

pub(crate) type Act = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) fn send(actions: &ShellActions, a: ShellAction) -> Act {
    let actions = actions.clone();
    Rc::new(move |_, _| actions.dispatch(&a))
}

pub(crate) fn tr(locale: AppLocale, zh: &'static str, en: &'static str) -> &'static str {
    if locale == AppLocale::EnUs { en } else { zh }
}

pub(crate) fn audit(id: impl Into<String>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let id = id.into();
    move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx)
}

// ---------------------------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------------------------

/// The page inks plus one accent family printed from the cover. `hero` is the deep field the
/// decoder card sits on; `glow` is the light ink printed on top of it.
#[derive(Clone, Copy)]
pub(crate) struct Pal {
    pub dark: bool,
    pub page: Hsla,
    pub ink: Hsla,
    pub mute: Hsla,
    pub soft: Hsla,
    pub hair: Hsla,
    pub field: Hsla,
    pub lift: Hsla,
    pub accent: Hsla,
    pub on: Hsla,
    pub wash: Hsla,
    pub paper: Hsla,
    pub solid: Hsla,
    pub hero: Hsla,
    pub hero_ink: Hsla,
    pub glow: Hsla,
    pub good: Hsla,
    pub warn: Hsla,
}

const NOVA_BLUE: u32 = 0x315ac6;
const SHADE_SECS: f32 = 0.9;

fn lab_of(rgb: u32) -> [f32; 3] {
    let c = |s: u32| ((rgb >> s) & 0xff) as f64 / 255.;
    let [l, a, b] = twilight_gpu_fx::color::srgb_to_oklab(c(16), c(8), c(0));
    [l as f32, a as f32, b as f32]
}

fn lch(l: f32, c: f32, h: f32) -> Hsla {
    let [r, g, b] =
        twilight_gpu_fx::color::oklab_to_gamut_srgb(l as f64, (c * h.cos()) as f64, (c * h.sin()) as f64);
    Rgba { r: r as f32, g: g as f32, b: b as f32, a: 1. }.into()
}

fn lab_of_hsla(c: Hsla) -> [f32; 3] {
    let c: Rgba = c.into();
    let [l, a, b] = twilight_gpu_fx::color::srgb_to_oklab(c.r as f64, c.g as f64, c.b as f64);
    [l as f32, a as f32, b as f32]
}

/// Grey covers give no hue worth printing, so they fall back to the Nova blue.
/// A fixed accent in the look replaces every cover.
fn seed(cover: Option<u32>) -> [f32; 3] {
    if let Some(fixed) = twilight_ui::nova::fixed_accent(false) {
        return lab_of_hsla(fixed);
    }
    let fallback = lab_of(NOVA_BLUE);
    cover.map_or(fallback, |rgb| {
        let s = lab_of(rgb);
        if (s[1] * s[1] + s[2] * s[2]).sqrt() < 0.035 { fallback } else { s }
    })
}

struct Shade {
    from: [f32; 3],
    to: [f32; 3],
    at: Instant,
}

/// The cover tone eases through OkLab when the track changes, so the console re-inks smoothly.
fn shade(key: ElementId, target: [f32; 3], mo: &Mo, w: &mut Window, cx: &mut App) -> [f32; 3] {
    let state = w.use_keyed_state(key, cx, |_, _| Shade {
        from: target,
        to: target,
        at: Instant::now(),
    });
    let on = mo.on;
    let (v, moving) = state.update(cx, |s, _| {
        let sample = |s: &Shade| {
            let k = cubic_io(s.at.elapsed().as_secs_f32() / SHADE_SECS);
            std::array::from_fn(|i| s.from[i] + (s.to[i] - s.from[i]) * k)
        };
        if (0..3).any(|i| (target[i] - s.to[i]).abs() > 1e-4) {
            s.from = sample(s);
            s.to = target;
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < SHADE_SECS && s.from != s.to)
    });
    if moving {
        mo.want.set(true);
    }
    v
}

impl Pal {
    pub(crate) fn new(cover: Option<u32>, mo: &Mo, w: &mut Window, cx: &mut App) -> Self {
        Self::keyed("hifi-nova-shade", cover, mo, w, cx)
    }

    /// A palette whose cover tone eases under its own key, for pages that print several.
    pub(crate) fn keyed(key: impl Into<ElementId>, cover: Option<u32>, mo: &Mo, w: &mut Window, cx: &mut App) -> Self {
        let (dark, page, ink) = {
            let theme = ActiveThemeState::for_window(w, cx);
            let dark = theme.is_some_and(|t| t.palette.is_dark);
            let page = theme
                .map(|t| Hsla { a: 1., ..t.tokens.color("surface.app") })
                .unwrap_or_else(|| hex(if dark { 0x141416 } else { 0xf6f5f1 }));
            let ink = theme
                .map(|t| t.palette.fg)
                .unwrap_or_else(|| hex(if dark { 0xf2f1ec } else { 0x17171b }));
            (dark, page, ink)
        };
        let s = shade(key.into(), seed(cover), mo, w, cx);
        let (c, h) = ((s[1] * s[1] + s[2] * s[2]).sqrt(), s[2].atan2(s[1]));
        // A grey fixed accent prints grey; otherwise the look scales the chroma.
        let k = if c < 0.03 { 0. } else { twilight_ui::nova::chroma() };
        let lch = |l: f32, c: f32, h: f32| lch(l, c * k, h);
        let tint = twilight_ui::nova::tint();
        let accent = if dark {
            lch(0.80, c.clamp(0.07, 0.13), h)
        } else {
            lch(0.53, c.clamp(0.09, 0.17), h)
        };
        let hero = if dark {
            lch(0.36, c.clamp(0.06, 0.12), h)
        } else {
            lch(0.40, c.clamp(0.07, 0.15), h)
        };
        Self {
            dark,
            page,
            ink,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            soft: mix(ink, page, twilight_ui::nova::mute(0.2)),
            hair: ink.opacity(twilight_ui::nova::hair(if dark { 0.12 } else { 0.1 })),
            field: mix(page, ink, if dark { 0.06 } else { 0.045 }),
            lift: if dark { mix(page, ink, 0.075) } else { mix(page, gpui::white(), 0.82) },
            accent,
            on: on_color(accent),
            wash: accent.opacity((if dark { 0.16 } else { 0.11 }) * tint.clamp(0.25, 1.6)),
            paper: mix(page, accent, (if dark { 0.1 } else { 0.08 }) * tint),
            solid: mix(page, accent, if dark { 0.2 } else { 0.14 }),
            hero,
            hero_ink: lch(0.975, 0.008, h),
            glow: lch(0.86, c.clamp(0.06, 0.14), h),
            good: hex(if dark { 0x62d3a2 } else { 0x13865d }),
            warn: hex(if dark { 0xf1b55f } else { 0xb4610f }),
        }
    }

    /// A flat field tinted by one ink.
    pub(crate) fn tint(&self, c: Hsla) -> Hsla {
        mix(self.page, c, if self.dark { 0.15 } else { 0.1 })
    }
    /// The empty part of a track or switch.
    pub(crate) fn track(&self) -> Hsla {
        mix(self.page, self.ink, if self.dark { 0.17 } else { 0.12 })
    }
    pub(crate) fn knob(&self) -> Hsla {
        if self.dark { mix(self.page, gpui::white(), 0.9) } else { gpui::white() }
    }
    pub(crate) fn hover_field(&self) -> Hsla {
        mix(self.page, self.ink, if self.dark { 0.1 } else { 0.08 })
    }
    /// Tooltip inks: a raised dark slip in either theme.
    pub(crate) fn hint_colors(&self) -> (Hsla, Hsla) {
        if self.dark {
            (mix(self.page, self.ink, 0.16), self.ink)
        } else {
            (hex(0x1d1d21), hex(0xf6f5f1))
        }
    }
}

/// Text that sits on a solid accent.
pub(crate) fn on_color(c: Hsla) -> Hsla {
    let r: Rgba = c.into();
    if 0.2126 * r.r + 0.7152 * r.g + 0.0722 * r.b > 0.55 {
        hex(0x17171b)
    } else {
        hex(0xfbfbfa)
    }
}

pub(crate) fn ring(c: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: c.opacity(0.38),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(3.),
        inset: false,
    }]
}

pub(crate) fn float_shadow(dark: bool) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: gpui::black().opacity(if dark { 0.42 } else { 0.1 }),
            offset: point(px(0.), px(18.)),
            blur_radius: px(44.),
            spread_radius: px(0.),
            inset: false,
        },
        BoxShadow {
            color: gpui::black().opacity(if dark { 0.24 } else { 0.05 }),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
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

pub(crate) fn posed_at(el: impl IntoElement, scale: f32, x: f32, y: f32, pivot: (f32, f32)) -> AnyElement {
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

pub(crate) fn posed(el: impl IntoElement, scale: f32, x: f32, y: f32) -> AnyElement {
    posed_at(el, scale, x, y, (0.5, 0.5))
}

/// Fades a block in while it settles from `dist` pixels below.
pub(crate) fn rise<E: Styled + IntoElement>(el: E, k: f32, dist: f32) -> AnyElement {
    if k >= 0.999 {
        el.into_any_element()
    } else {
        posed(el.opacity(k.max(0.)), 1., 0., dist * (1. - k))
    }
}

pub(crate) fn hei(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::hei())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * twilight_ui::nova::leading(1.45)).round()))
}

pub(crate) fn figure(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::num())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * 1.1).round()))
        .whitespace_nowrap()
        .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
}

/// Body copy: wraps, never shouts.
pub(crate) fn note(text: impl Into<SharedString>, color: Hsla) -> Div {
    hei(12.5, FontWeight::NORMAL).text_color(color).child(text.into())
}

// ---------------------------------------------------------------------------------------------
// Timelines
// ---------------------------------------------------------------------------------------------

/// A phase that advances at `rate` per second. Rates can ease to zero and back without the
/// jump a scaled clock would make, so loops slow to a stop when music pauses.
pub(crate) fn drive(key: impl Into<ElementId>, rate: f32, mo: &Mo, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| (0f32, Instant::now()));
    let on = mo.on;
    let v = state.update(cx, |s, _| {
        let now = Instant::now();
        let dt = now.duration_since(s.1).as_secs_f32().min(0.1);
        s.1 = now;
        if on {
            s.0 += dt * rate;
        }
        s.0
    });
    if on && rate.abs() > 1e-4 {
        mo.want.set(true);
    }
    v
}

struct Run {
    sig: u64,
    at: Instant,
}

/// Seconds since `sig` last changed. The clock is dropped with its element, so a page that
/// leaves and returns plays its entrance again.
pub(crate) fn run(key: impl Into<ElementId>, sig: u64, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| Run { sig, at: Instant::now() });
    state.update(cx, |s, _| {
        if s.sig != sig {
            s.sig = sig;
            s.at = Instant::now();
        }
        s.at.elapsed().as_secs_f32()
    })
}

pub(crate) fn signature(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Staggered entrance for the blocks of one page.
pub(crate) fn stagger(beat: &Beat, i: usize) -> f32 {
    beat.out(0.04 + i as f32 * 0.055, 0.62)
}

// ---------------------------------------------------------------------------------------------
// Marks
// ---------------------------------------------------------------------------------------------

fn sized(c: Canvas<()>, side: f32) -> Canvas<()> {
    c.w(px(side)).h(px(side)).flex_shrink_0()
}

/// The console's five keys: disc, half, quarter, ring, and three printed lines for lyrics.
pub(crate) fn mark(kind: usize, color: Hsla, side: f32) -> AnyElement {
    if kind == 4 {
        return sized(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    let s = side;
                    let t = (s * 0.22).max(2.);
                    let rows = [(0.18, 1.), (0.5, 0.7), (0.82, 0.86)];
                    let bars: Vec<Pts> = rows
                        .iter()
                        .map(|&(y, len)| {
                            let (y, x1) = (s * y, s * len - t / 2.);
                            vec![(t / 2., y - t / 2.), (x1, y - t / 2.), (x1, y + t / 2.), (t / 2., y + t / 2.)]
                        })
                        .collect();
                    fill_polys(w, o, &bars, color);
                    for (y, len) in rows {
                        dot(w, o, (t / 2., s * y), t / 2., color);
                        dot(w, o, (s * len - t / 2., s * y), t / 2., color);
                    }
                },
            ),
            side,
        )
        .into_any_element();
    }
    glyph(kind, color, side).into_any_element()
}

/// A tick that draws itself from its short arm to its long arm.
pub(crate) fn tick_mark(color: Hsla, side: f32, k: f32, width: f32) -> Canvas<()> {
    sized(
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
        ),
        side,
    )
}

/// A dashed ring, turned by `angle`: the shape that is still missing.
pub(crate) fn hollow(color: Hsla, side: f32, angle: f32, width: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (c, r) = (side / 2., side / 2. - width);
                for n in 0..12 {
                    let a0 = angle + n as f32 / 12. * TAU - PI / 2.;
                    stroke_line(w, o, &arc_pts(c, c, r, a0, a0 + TAU / 26.), false, width, color);
                }
            },
        ),
        side,
    )
}

/// An exclamation printed in a disc.
pub(crate) fn bang(disc: Hsla, ink: Hsla, side: f32, k: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let s = side;
                dot(w, o, (s / 2., s / 2.), s / 2., disc);
                let top = s * 0.27;
                let len = s * 0.3 * k.clamp(0., 1.);
                if len > 0.5 {
                    stroke_line(w, o, &[(s / 2., top), (s / 2., top + len)], false, s * 0.09, ink);
                    dot(w, o, (s / 2., top), s * 0.045, ink);
                    dot(w, o, (s / 2., top + len), s * 0.045, ink);
                }
                dot(w, o, (s / 2., s * 0.72), s * 0.06 * k.clamp(0., 1.), ink);
            },
        ),
        side,
    )
}

/// A chevron that turns from down to up as `flip` goes from 0 to 1.
pub(crate) fn chevron(color: Hsla, side: f32, flip: f32, width: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let k = cubic_io(flip);
                let (l, r) = (side * 0.2, side * 0.8);
                let (edge, tip) = (side * (0.36 + 0.28 * k), side * (0.64 - 0.28 * k));
                stroke_line(w, o, &[(l, edge), (side / 2., tip), (r, edge)], false, width, color);
            },
        ),
        side,
    )
}

/// Two arrows chasing round a circle, turned by `angle`.
pub(crate) fn retry(color: Hsla, side: f32, angle: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (c, r) = (side / 2., side * 0.34);
                for half in [0., PI] {
                    let (a0, a1) = (angle + half + 0.25, angle + half + PI - 0.35);
                    stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 1.7, color);
                    let (ex, ey) = (c + r * a1.cos(), c + r * a1.sin());
                    let (tx, ty) = (-a1.sin(), a1.cos());
                    let (nx, ny) = (a1.cos(), a1.sin());
                    let h = side * 0.15;
                    fill_polys(
                        w,
                        o,
                        &[vec![(ex + tx * h, ey + ty * h), (ex + nx * h, ey + ny * h), (ex - nx * h, ey - ny * h)]],
                        color,
                    );
                }
            },
        ),
        side,
    )
}

/// A gear of six teeth that turns by `angle`.
pub(crate) fn gear(color: Hsla, side: f32, angle: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let c = side / 2.;
                stroke_line(w, o, &circle_pts(c, c, side * 0.25, 48), true, 1.8, color);
                for n in 0..8 {
                    let a = angle + n as f32 / 8. * TAU;
                    let (r0, r1) = (side * 0.36, side * 0.47);
                    stroke_line(
                        w,
                        o,
                        &[(c + r0 * a.cos(), c + r0 * a.sin()), (c + r1 * a.cos(), c + r1 * a.sin())],
                        false,
                        2.2,
                        color,
                    );
                }
            },
        ),
        side,
    )
}

/// A loudspeaker: a box, a cone, and `waves` arcs that breathe out with `k`.
pub(crate) fn speaker(color: Hsla, side: f32, waves: usize, k: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let s = side;
                fill_polys(
                    w,
                    o,
                    &[vec![
                        (s * 0.12, s * 0.38),
                        (s * 0.3, s * 0.38),
                        (s * 0.52, s * 0.18),
                        (s * 0.52, s * 0.82),
                        (s * 0.3, s * 0.62),
                        (s * 0.12, s * 0.62),
                    ]],
                    color,
                );
                for i in 0..waves {
                    let r = s * (0.16 + 0.14 * i as f32) * (0.85 + 0.15 * k);
                    stroke_line(w, o, &arc_pts(s * 0.56, s * 0.5, r, -0.8, 0.8), false, 1.6, color.opacity(1. - 0.3 * i as f32));
                }
            },
        ),
        side,
    )
}

/// Three faders: the mark of a pro interface.
pub(crate) fn faders(color: Hsla, side: f32) -> Canvas<()> {
    sized(
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let s = side;
                for (i, h) in [0.62_f32, 0.32, 0.5].into_iter().enumerate() {
                    let x = s * (0.22 + 0.28 * i as f32);
                    stroke_line(w, o, &[(x, s * 0.14), (x, s * 0.86)], false, 1.4, color.opacity(0.55));
                    dot(w, o, (x, s * h), s * 0.11, color);
                }
            },
        ),
        side,
    )
}

/// One period of a sine whose sign follows `flip` (0 normal, 1 inverted).
pub(crate) fn wave_mark(color: Hsla, width: f32, height: f32, flip: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let amp = (height / 2. - 1.5) * (flip.clamp(0., 1.) * PI).cos();
            let pts: Vec<_> = (0..=40)
                .map(|i| {
                    let t = i as f32 / 40.;
                    (t * width, height / 2. - amp * (t * TAU).sin())
                })
                .collect();
            stroke_line(w, o, &pts, false, 1.8, color);
        },
    )
    .w(px(width))
    .h(px(height))
    .flex_shrink_0()
}

// ---------------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------------

pub(crate) fn card(p: &Pal) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(16.))
        .rounded(twilight_ui::nova::rad(24.))
        .bg(p.lift)
}

/// A section heading: a key mark, a short Chinese title and a quiet note on the right.
pub(crate) fn head(kind: usize, title: &str, meta: Option<AnyElement>, p: &Pal) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .w_full()
        .min_w_0()
        .child(mark(kind, p.accent, 10.))
        .child(hei(15.5, FontWeight::BOLD).text_color(p.ink).whitespace_nowrap().child(title.to_owned()))
        .child(div().flex_1())
        .children(meta)
}

pub(crate) fn meta(text: impl Into<SharedString>, p: &Pal) -> AnyElement {
    hei(12.5, FontWeight::MEDIUM)
        .text_color(p.mute)
        .whitespace_nowrap()
        .truncate()
        .min_w_0()
        .child(text.into())
        .into_any_element()
}

/// A short status in its own tone: a small disc and a word.
pub(crate) fn badge(text: impl Into<SharedString>, tone: Hsla, p: &Pal) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(11.))
        .rounded_full()
        .bg(tone.opacity(if p.dark { 0.16 } else { 0.11 }))
        .text_color(tone)
        .child(div().size(px(6.)).rounded_full().bg(tone))
        .child(hei(12., FontWeight::SEMIBOLD).whitespace_nowrap().child(text.into()))
}

/// A warning printed on its own flat field.
pub(crate) fn caution(text: impl Into<SharedString>, p: &Pal) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(14.))
        .py(px(11.))
        .rounded(twilight_ui::nova::rad(18.))
        .bg(p.tint(p.warn))
        .child(div().pt(px(2.)).child(bang(p.warn, p.page, 15., 1.)))
        .child(note(text, mix(p.warn, p.ink, 0.35)).flex_1().min_w_0())
}

/// Tooltip view: inverse ink, soft corners.
pub(crate) struct Hint {
    pub text: SharedString,
    pub bg: Hsla,
    pub fg: Hsla,
}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(300.))
            .px(px(12.))
            .py(px(8.))
            .rounded(twilight_ui::nova::rad(14.))
            .bg(self.bg)
            .text_color(self.fg)
            .font_family(twilight_ui::nova::hei())
            .text_size(px(12.5))
            .line_height(px(18.))
            .child(self.text.clone())
    }
}

// ---------------------------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------------------------

/// The one way every console control is pressed: audit rect, button role, keyboard focus and a
/// click that never reaches the shell behind the panel. GPUI turns Enter and Space on a focused
/// element into the same click.
pub(crate) fn press(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    enabled: bool,
    body: Div,
    act: Act,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    body.on_children_prepainted(audit(id.to_string()))
        .id(ElementId::Name(id))
        .role(gpui::Role::Button)
        .aria_label(label.into())
        .focusable()
        .tab_stop(enabled)
        .when(enabled, move |d| {
            d.cursor_pointer().on_click(move |_, w, cx| {
                cx.stop_propagation();
                act(w, cx)
            })
        })
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pill {
    Solid,
    Soft,
    Ghost,
}

/// A 34px pill with a hover that fills and lifts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pill(
    id: impl Into<SharedString>,
    label: &str,
    style: Pill,
    enabled: bool,
    act: Act,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (el, hv) = pill_core(id, label, label, style, enabled, act, p, mo, w, cx);
    posed(el, 1. + 0.04 * hv, 0., 0.)
}

/// The pill before its hover pose, for callers that add handlers or a separate spoken label.
/// Returns the element and its hover level; pose it with `posed(el, 1. + 0.04 * hv, 0., 0.)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pill_core(
    id: impl Into<SharedString>,
    label: &str,
    aria: &str,
    style: Pill,
    enabled: bool,
    act: Act,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, f32) {
    let id: SharedString = id.into();
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let (bg, fg) = match style {
        Pill::Solid => (mix(p.accent, p.ink, 0.14 * hv), p.on),
        Pill::Soft => (mix(p.wash, p.accent, hv), mix(p.accent, p.on, hv)),
        Pill::Ghost => (mix(p.field, p.hover_field(), hv), p.ink),
    };
    let accent = p.accent;
    let el = press(
        id,
        aria.to_owned(),
        enabled,
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(34.))
            .px(px(15.))
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .child(hei(13., FontWeight::SEMIBOLD).whitespace_nowrap().child(label.to_owned())),
        act,
    )
    .flex_shrink_0()
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |d| d.opacity(0.42));
    (el, hv)
}

/// A pill switch. The knob travels like a drop: it stretches across and settles.
pub(crate) fn switch(k: f32, enabled: bool, p: &Pal, tint: Hsla, height: f32) -> Div {
    let (tw, th) = (height * 1.72, height);
    let pad = (height * 0.12).max(2.5);
    let d = th - pad * 2.;
    let travel = tw - pad * 2. - d;
    let stretch = (k.clamp(0., 1.) * PI).sin() * d * 0.42;
    div()
        .relative()
        .flex_shrink_0()
        .w(px(tw))
        .h(px(th))
        .rounded_full()
        .bg(mix(p.track(), tint, k))
        .when(!enabled, |d| d.opacity(0.45))
        .child(
            div()
                .absolute()
                .top(px(pad))
                .left(px(pad + (travel - stretch) * k))
                .w(px(d + stretch))
                .h(px(d))
                .rounded_full()
                .bg(p.knob())
                .shadow(vec![BoxShadow {
                    color: gpui::black().opacity(if p.dark { 0.3 } else { 0.14 }),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                    inset: false,
                }]),
        )
}

/// A thick printed slider with a ring thumb. Dragging captures the pointer like the shared
/// slider (window-level moves, commit on release anywhere); arrows, Home and End step it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn slider(
    id: impl Into<SharedString>,
    audit_id: impl Into<SharedString>,
    value: f64,
    range: (f64, f64, f64),
    origin: f64,
    disabled: bool,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
    on_change: impl Fn(f64, bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id: SharedString = id.into();
    let audit_id: SharedString = audit_id.into();
    let (min, max, step) = range;
    let span = (max - min).max(1e-9);
    let (bounds, dragging) = w
        .use_keyed_state(format!("{id}-nova-drag"), cx, |_, _| {
            (Rc::new(Cell::new(Bounds::<Pixels>::default())), Rc::new(Cell::new(false)))
        })
        .read(cx)
        .clone();
    let held = dragging.get() && !disabled;
    let target = (((value - min) / span).clamp(0., 1.)) as f32;
    let r = glide(format!("{id}-nova-value"), target, if held { 0.05 } else { 0.2 }, mo, w, cx);
    let r0 = (((origin - min) / span).clamp(0., 1.)) as f32;
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let lift = glide(
        format!("{id}-nova-lift"),
        if held { 1. } else if disabled { 0. } else { hv * 0.6 },
        0.22,
        mo,
        w,
        cx,
    );
    let knob = 18. + 4. * lift;
    let (lo, hi) = (r.min(r0), r.max(r0));
    let accent = p.accent;
    let pick = move |rect: Bounds<Pixels>, x: Pixels| {
        let width = rect.size.width.as_f32();
        let u = if width <= 0. { 0. } else { ((x - rect.origin.x).as_f32() / width).clamp(0., 1.) };
        twilight_ui::ratio_to_range_value(u as f64, min, max, step)
    };
    let on_change: Rc<dyn Fn(f64, bool, &mut Window, &mut App)> = Rc::new(on_change);
    let mut el = div()
        .id(ElementId::Name(id.clone()))
        .relative()
        .w_full()
        .h(px(26.))
        .rounded_full()
        .on_hover(track_hover(&over))
        .focus_visible(move |s| s.shadow(ring(accent)))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(10.))
                .h(px(6.))
                .rounded_full()
                .bg(p.track())
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(gpui::relative(lo))
                        .w(gpui::relative((hi - lo).max(0.)))
                        .rounded_full()
                        .bg(p.accent),
                ),
        )
        .when(r0 > 0.001, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left(gpui::relative(r0))
                    .ml(px(-1.))
                    .w(px(2.))
                    .h(px(14.))
                    .rounded_full()
                    .bg(p.mute.opacity(0.55)),
            )
        })
        .child(
            div()
                .absolute()
                .top(px(13. - knob / 2.))
                .left(gpui::relative(r))
                .ml(px(-knob / 2.))
                .size(px(knob))
                .rounded_full()
                .bg(p.knob())
                .border(px(4.5))
                .border_color(p.accent)
                .shadow(vec![BoxShadow {
                    color: p.accent.opacity(0.24 * lift),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(6. * lift),
                    inset: false,
                }]),
        );
    if disabled {
        el = el.opacity(0.42);
    } else {
        let (b_paint, d_paint, cb_paint) = (bounds.clone(), dragging.clone(), on_change.clone());
        let (b_down, d_down, cb_down) = (bounds.clone(), dragging.clone(), on_change.clone());
        let (b_up, d_up, cb_up) = (bounds.clone(), dragging.clone(), on_change.clone());
        let (b_out, d_out, cb_out) = (bounds, dragging, on_change.clone());
        let cb_key = on_change;
        let nudge = if step > 0. { step } else { span / 100. };
        el = el
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .child(
                canvas(
                    move |b, _, _| b,
                    move |b, _, w, _| {
                        b_paint.set(b);
                        let (b, d, cb) = (b_paint.clone(), d_paint.clone(), cb_paint.clone());
                        w.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, w, cx| {
                            if phase == gpui::DispatchPhase::Bubble && d.get() && ev.dragging() {
                                cb(pick(b.get(), ev.position.x), false, w, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .on_mouse_down(gpui::MouseButton::Left, move |ev, w, cx| {
                cx.stop_propagation();
                d_down.set(true);
                cb_down(pick(b_down.get(), ev.position.x), false, w, cx);
                w.refresh();
            })
            .on_mouse_up(gpui::MouseButton::Left, move |ev, w, cx| {
                if d_up.replace(false) {
                    cb_up(pick(b_up.get(), ev.position.x), true, w, cx);
                    w.refresh();
                }
            })
            .on_mouse_up_out(gpui::MouseButton::Left, move |ev, w, cx| {
                if d_out.replace(false) {
                    cb_out(pick(b_out.get(), ev.position.x), true, w, cx);
                    w.refresh();
                }
            })
            .on_key_down(move |e, w, cx| {
                let next = match e.keystroke.key.as_str() {
                    "left" | "down" => value - nudge,
                    "right" | "up" => value + nudge,
                    "pageup" => value + nudge * 10.,
                    "pagedown" => value - nudge * 10.,
                    "home" => min,
                    "end" => max,
                    _ => return,
                };
                cx.stop_propagation();
                w.prevent_default();
                let v = twilight_ui::ratio_to_range_value((next - min) / span, min, max, step);
                cb_key(v, true, w, cx);
            });
    }
    div()
        .w_full()
        .on_children_prepainted(audit(audit_id.to_string()))
        .child(el)
        .into_any_element()
}

/// One labelled select in Nova print: a field pill whose menu unfolds from the corner.
pub(crate) struct PickSpec<'a> {
    pub id: &'static str,
    pub label: &'a str,
    pub value: &'a str,
    pub options: Vec<(String, String)>,
    pub disabled: bool,
    pub open: bool,
}

pub(crate) type Toggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type Choose = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub(crate) fn pick(spec: PickSpec, toggle: Toggle, choose: Choose, p: &Pal, mo: &Mo, w: &mut Window, cx: &mut App) -> Div {
    let id = spec.id;
    let open = spec.open && !spec.disabled;
    let selected = spec
        .options
        .iter()
        .find(|(k, _)| k == spec.value)
        .map(|(_, l)| l.clone())
        .unwrap_or_else(|| spec.value.to_owned());
    let k = glide(format!("{id}-nova-open"), if open { 1. } else { 0. }, 0.28, mo, w, cx);
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let hv = if spec.disabled { 0. } else { hv };
    let width = w
        .use_keyed_state(format!("{id}-nova-width"), cx, |_, _| Rc::new(Cell::new(0f32)))
        .read(cx)
        .clone();
    let keys: Vec<String> = spec.options.iter().map(|(k, _)| k.clone()).collect();
    let index = keys.iter().position(|k| k == spec.value).unwrap_or(0);
    let accent = p.accent;
    let trigger_id = format!("{id}-trigger");
    let mut trigger = div()
        .on_children_prepainted(audit(trigger_id.clone()))
        .id(SharedString::from(trigger_id))
        .role(gpui::Role::ComboBox)
        .aria_label(spec.label.to_owned())
        .aria_expanded(open)
        .focusable()
        .tab_stop(!spec.disabled)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .h(px(44.))
        .px(px(16.))
        .rounded(twilight_ui::nova::rad(16.))
        .bg(mix(mix(p.field, p.hover_field(), hv), p.solid, k))
        .text_color(mix(p.ink, p.accent, k))
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .child(
            hei(13.5, FontWeight::MEDIUM)
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .truncate()
                .child(selected),
        )
        .child(chevron(mix(p.mute, p.accent, k), 12., k, 1.6));
    if spec.disabled {
        trigger = trigger.opacity(0.45);
    } else {
        let (click, keys_toggle, keys_choose) = (toggle.clone(), toggle.clone(), choose.clone());
        let keys = keys.clone();
        trigger = trigger
            .cursor_pointer()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                click(!open, w, cx)
            })
            .on_key_down(move |e, w, cx| {
                if keys.is_empty() {
                    return;
                }
                let next = match e.keystroke.key.as_str() {
                    "up" => Some(index.saturating_sub(1)),
                    "down" => Some((index + 1).min(keys.len() - 1)),
                    "home" => Some(0),
                    "end" => Some(keys.len() - 1),
                    "escape" if open => {
                        keys_toggle(false, w, cx);
                        None
                    }
                    _ => return,
                };
                if let Some(i) = next {
                    keys_choose(&keys[i], w, cx);
                }
                cx.stop_propagation();
                w.prevent_default();
            });
    }
    let measure = width.clone();
    let mut field = div()
        .relative()
        .w_full()
        .min_w_0()
        .on_children_prepainted(move |b, _, cx| {
            if let Some(r) = b.first() {
                measure.set(r.size.width.as_f32());
            }
            twilight_ui::audit::record(id.into(), b, cx)
        })
        .child(trigger);
    if open && !spec.options.is_empty() {
        let t = run(format!("{id}-nova-menu"), 0, w, cx);
        let beat = mo.beat(Some(t));
        let kin = beat.out(0., 0.34);
        let mut list = div()
            .id(SharedString::from(format!("{id}-nova-list")))
            .flex()
            .flex_col()
            .min_w(px(width.get().max(180.)))
            .max_h(px(340.))
            .overflow_y_scroll()
            .p(px(6.))
            .gap(px(2.))
            .rounded(twilight_ui::nova::rad(22.))
            .bg(if p.dark { mix(p.page, p.ink, 0.1) } else { gpui::white().into() })
            .shadow(float_shadow(p.dark));
        for (idx, (key, label)) in spec.options.iter().enumerate() {
            let sel = key == spec.value;
            let opt_id = format!("{id}-opt-{idx}");
            let (choose, toggle) = (choose.clone(), toggle.clone());
            let key = key.clone();
            let ko = beat.out(0.04 + idx as f32 * 0.03, 0.4);
            let hover_bg = if sel { p.solid } else { p.field };
            let row = div()
                .on_children_prepainted(audit(opt_id.clone()))
                .id(SharedString::from(opt_id))
                .role(gpui::Role::ListBoxOption)
                .aria_selected(sel)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .h(px(40.))
                .px(px(12.))
                .rounded(twilight_ui::nova::rad(15.))
                .bg(if sel { p.wash } else { Hsla::transparent_black() })
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .text_color(if sel { p.accent } else { p.ink })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    choose(&key, w, cx);
                    toggle(false, w, cx);
                })
                .child(
                    hei(13.5, if sel { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .whitespace_nowrap()
                        .child(label.clone()),
                )
                .when(sel, |d| d.child(tick_mark(p.accent, 14., beat.out(0.16, 0.5), 1.8)));
            list = list.child(rise(row, ko, 6.));
        }
        let close = toggle.clone();
        let menu = posed_at(list.opacity(kin), 0.94 + 0.06 * kin, 0., -8. * (1. - kin), (0., 0.));
        field = field.child(
            div().h_0().w_full().child(
                deferred(
                    anchored()
                        .snap_to_window()
                        .anchor(Anchor::TopLeft)
                        .offset(point(px(0.), px(6.)))
                        .child(
                            div()
                                .occlude()
                                .on_mouse_down_out(move |_, w, cx| close(false, w, cx))
                                .child(menu),
                        ),
                )
                .with_priority(10),
            ),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .flex_1()
        .min_w_0()
        .child(hei(12.5, FontWeight::MEDIUM).text_color(p.mute).child(spec.label.to_owned()))
        .child(field)
}

/// A navigation row: a key mark, a title, a note and an arrow that slides on hover.
#[allow(clippy::too_many_arguments)]
pub(crate) fn link(
    id: impl Into<SharedString>,
    kind: usize,
    title: &str,
    sub: &str,
    enabled: bool,
    act: Act,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: SharedString = id.into();
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let accent = p.accent;
    press(
        id,
        title.to_owned(),
        enabled,
        div()
            .flex()
            .items_center()
            .gap(px(13.))
            .w_full()
            .px(px(14.))
            .py(px(12.))
            .rounded(twilight_ui::nova::rad(18.))
            .bg(mix(Hsla::transparent_black(), p.field, hv))
            .child(
                div()
                    .size(px(34.))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(mix(p.wash, p.accent, hv))
                    .child(mark(kind, mix(p.accent, p.on, hv), 11.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(title.to_owned()))
                    .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(sub.to_owned())),
            )
            .child(posed(
                arrow(mix(p.mute, p.accent, hv), 1.6).w(px(16.)).h(px(10.)).flex_shrink_0(),
                1.,
                4. * hv,
                0.,
            )),
        act,
    )
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |d| d.opacity(0.45))
    .into_any_element()
}

/// A row with a title, a note and a switch at its end; the whole row is the target.
#[allow(clippy::too_many_arguments)]
pub(crate) fn switch_row(
    id: impl Into<SharedString>,
    title: &str,
    sub: &str,
    on: bool,
    enabled: bool,
    act: Act,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: SharedString = id.into();
    let k = glide(format!("{id}-nova-knob"), if on { 1. } else { 0. }, 0.34, mo, w, cx);
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let accent = p.accent;
    press(
        id,
        title.to_owned(),
        enabled,
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .px(px(14.))
            .py(px(11.))
            .rounded(twilight_ui::nova::rad(18.))
            .bg(mix(p.field, p.hover_field(), hv))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).child(title.to_owned()))
                    .when(!sub.is_empty(), |d| {
                        d.child(hei(12., FontWeight::NORMAL).text_color(p.mute).child(sub.to_owned()))
                    }),
            )
            .child(switch(k, enabled, p, p.accent, 26.)),
        act,
    )
    .aria_selected(on)
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |d| d.opacity(0.55))
    .into_any_element()
}

/// Splits a figure such as `12.0 ms` into its number and unit.
pub(crate) fn split_unit(s: &str) -> (String, String) {
    let s = s.trim();
    match s.rsplit_once(' ') {
        Some((n, u)) if n.parse::<f64>().is_ok() => (n.to_owned(), u.to_owned()),
        _ => (s.to_owned(), String::new()),
    }
}
