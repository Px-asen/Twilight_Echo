//! The streaming home's hero: a colour field taken from today's front cover, the day of the
//! month set in dots, and the recommendation dealt as a stack of covers. The front cover is
//! the real image; the ones behind it are halftone proofs printed in the field's inks, each cut
//! out of the one behind by a ring of the field colour. When the stack turns, the front is
//! dealt off to the right, every proof steps forward and grows, the new front develops from
//! its proof into the image, and the field crossfades to the new cover's colour.

use super::echo::*;
use super::*;
use gpui::{Bounds, MouseMoveEvent, Pixels, Point, Role, canvas, fill, point, size};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use twilight_pages::local_pages::echo_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    /// Today's recommendation, dealt from its covers.
    Ready,
    /// The section came back empty.
    Empty,
    /// The provider needs a login before it recommends anything.
    Locked,
    /// The first load is still running.
    Loading,
}

/// Scale and leftward shift (in front-cover sides) of each slot of the stack.
const SC: [f32; 5] = [1., 0.82, 0.66, 0.52, 0.4];
const SHIFT: [f32; 5] = [0., 0.36, 0.66, 0.92, 1.14];
/// The ring of field colour that cuts each proof out of the one behind it.
const GAP: f32 = 6.;
const TURN_SECS: f32 = 1.15;

/// The hero's layout for a content width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stage {
    pub wide: bool,
    /// Wide: the field's height. Stacked: the height of the region above the copy.
    pub h: f32,
    pub pad: f32,
    pub text_w: f32,
    /// The front cover's side and position.
    pub s: f32,
    pub x: f32,
    pub y: f32,
    /// Proofs behind the front.
    pub g: usize,
    pub r: f32,
    /// Pitch of the date's dot matrix.
    pub q: f32,
}

pub(super) fn stage(cw: f32, vh: f32) -> Stage {
    if cw >= 820. {
        let h = (vh * 0.46).clamp(360., 420.);
        let pad = 44.;
        let text_w = (cw * 0.3).clamp(340., 400.);
        let s_max = h - 114.;
        let avail = cw - pad - (pad + text_w + 40.);
        // Always keep at least one proof behind the front: shrink the cover before dropping it.
        let (mut g, mut s) = (1, s_max.min(avail / (1. + SHIFT[1])));
        for k in (2..=3).rev() {
            let fit = avail / (1. + SHIFT[k]);
            if fit >= 0.86 * s_max {
                (g, s) = (k, s_max.min(fit));
                break;
            }
        }
        // The cover and its caption sit centred in the field's height.
        let y = ((h - s - 34.) / 2.).max(36.);
        Stage { wide: true, h, pad, text_w, s, x: cw - pad - s, y, g, r: 28., q: 11. }
    } else {
        let pad = 26.;
        let s = (cw * 0.46).clamp(150., 260.);
        let x = cw - pad - s;
        let q = ((x - pad - 14.) / 11.).clamp(5., 9.);
        let room = x - (pad + 11. * q + 24.);
        let g = (1..=3).rev().find(|k| SHIFT[*k] * s <= room).unwrap_or(0);
        Stage { wide: false, h: pad + s + 50., pad, text_w: cw - 2. * pad, s, x, y: pad, g, r: 24., q }
    }
}

/// Where slot `p` of the stack sits: left, top, side and alpha. Slot 0 is the front and
/// fractional slots interpolate; negative slots are being dealt off to the right.
pub(super) fn layer(st: &Stage, g: usize, p: f32) -> (f32, f32, f32, f32) {
    let s = st.s;
    if p < 0. {
        return (st.x + 0.22 * s * -p, st.y, s, (1. + p).max(0.));
    }
    let i = (p.floor() as usize).min(4);
    let j = (i + 1).min(4);
    let t = (p - i as f32).clamp(0., 1.);
    let sc = SC[i] + (SC[j] - SC[i]) * t;
    let sh = SHIFT[i] + (SHIFT[j] - SHIFT[i]) * t;
    let side = sc * s;
    let alpha = if p > g as f32 { (g as f32 + 1. - p).clamp(0., 1.) } else { 1. };
    (st.x - sh * s, st.y + s - side, side, alpha)
}

const DIGITS: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
];

/// Whether dot (`col`, `row`) of the 11×7 date matrix is lit for `day`: two 5×7 digits with a
/// blank column between them.
pub(super) fn lit(day: u32, col: usize, row: usize) -> bool {
    let (d, c) = match col {
        0..=4 => ((day / 10 % 10) as usize, col),
        6..=10 => ((day % 10) as usize, col - 6),
        _ => return false,
    };
    row < 7 && DIGITS[d][row] >> (4 - c) & 1 == 1
}

fn month_cn(m: u32) -> &'static str {
    ["一月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "十一月", "十二月"][(m as usize + 11) % 12]
}

fn weekday_cn(i: u32) -> &'static str {
    ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"][i as usize % 7]
}

fn ramp(t: f32, delay: f32, dur: f32) -> f32 {
    ((t - delay) / dur).clamp(0., 1.)
}

fn disc(w: &mut Window, o: Point<Pixels>, x: f32, y: f32, r: f32, color: Hsla) {
    if r < 0.3 || color.a <= 0.002 {
        return;
    }
    let d = px(r * 2.);
    w.paint_quad(fill(Bounds::new(point(o.x + px(x - r), o.y + px(y - r)), size(d, d)), color).corner_radii(px(r)));
}

fn rounded(w: &mut Window, o: Point<Pixels>, x: f32, y: f32, side: f32, r: f32, color: Hsla) {
    if color.a <= 0.002 || side <= 0. {
        return;
    }
    w.paint_quad(fill(Bounds::new(point(o.x + px(x), o.y + px(y)), size(px(side), px(side))), color).corner_radii(px(r)));
}

/// One layer of the stack as painted.
struct Plate {
    p: f32,
    left: f32,
    top: f32,
    side: f32,
    alpha: f32,
    screen: Rc<Screen>,
    ink: Hsla,
    /// The front cover's image covers this plate completely, so its dots are not printed.
    covered: bool,
}

/// Motion and colours the stack canvas paints with.
#[derive(Clone, Copy)]
struct Print {
    /// Seconds into the print wave, or a large number once printed.
    wave: f32,
    clock: f32,
    /// How much the proofs breathe: with the music, or while loading.
    breathe: f32,
    invert: bool,
    /// The front cover's side; proofs scale their corners and screen with it.
    front: f32,
    bg: Hsla,
    plate: Hsla,
    pitch: f32,
    radius: f32,
}

fn paint_stack(w: &mut Window, o: Point<Pixels>, plates: &[Plate], k: Print) {
    for (i, pl) in plates.iter().enumerate() {
        if pl.alpha <= 0.01 {
            continue;
        }
        let rel = (pl.side / k.front.max(1.)).min(1.);
        let rad = k.radius * rel;
        if pl.p > 0.02 {
            rounded(w, o, pl.left - GAP, pl.top - GAP, pl.side + 2. * GAP, rad + GAP, k.bg.opacity(pl.alpha));
        }
        rounded(w, o, pl.left, pl.top, pl.side, rad, k.plate.opacity(k.plate.a * pl.alpha));
        if pl.covered {
            continue;
        }
        // Everything right of the next opaque layer's ring is hidden behind it.
        let cull = plates[i + 1..].iter().find(|n| n.alpha >= 0.99 && n.p < pl.p).map(|n| (n.left - GAP, n.top - GAP));
        let pitch = twilight_ui::nova::pitch(k.pitch * (0.72 + 0.28 * rel));
        let n = (pl.side / pitch).floor().max(1.) as usize;
        let step = pl.side / n as f32;
        let ink = pl.ink.opacity(pl.alpha);
        for row in 0..n {
            for col in 0..n {
                let (lx, ly) = ((col as f32 + 0.5) * step, (row as f32 + 0.5) * step);
                let (x, y) = (pl.left + lx, pl.top + ly);
                if let Some((cx, cy)) = cull
                    && x > cx
                    && y > cy
                {
                    continue;
                }
                let (u, v) = (lx / pl.side, ly / pl.side);
                let cover = pl.screen.at(u, v, k.invert);
                // The proof prints from the right, as if it ran through a press.
                let printed = expo(k.wave * 1.9 - (1. - u) * 0.9);
                let breathe = 1. + k.breathe * (k.clock * 2.6 - u * 5. - v * 1.5 - pl.p * 1.3).sin();
                let r = twilight_ui::nova::dot(0.5 * step * 1.04 * cover.sqrt() * printed * breathe);
                if r < 0.4 || !clear_of_corners(lx, ly, r, pl.side, pl.side, rad) {
                    continue;
                }
                disc(w, o, x, y, r, ink);
            }
        }
    }
}

/// A text link drawn on the field.
fn field_link(e: &Echo, f: &Field, id: &str, label: &str, act: Listener, w: &mut Window, cx: &mut App) -> AnyElement {
    let (state, hv) = hover(format!("se-hv-{id}"), &e.mo, w, cx);
    let color = mix(f.soft, f.text, hv);
    let el = div()
        .id(SharedString::from(id.to_owned()))
        .role(Role::Link)
        .aria_label(label.to_owned())
        .focusable()
        .tab_index(0)
        .focus_visible(|d| d.underline())
        .h(px(46.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .on_hover(track_hover(&state))
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            act(ev, w, cx)
        })
        .child(hei(15., FontWeight::MEDIUM).line_height(px(22.)).text_color(color).whitespace_nowrap().child(label.to_owned()))
        .child(posed(arrow(color, 1.5).w(px(18.)).h(px(10.)), 1., 5. * hv, 0.));
    audit(id, el).into_any_element()
}

/// The proof stack's turning state.
struct Deck {
    front: usize,
    from: usize,
    at: Instant,
}

impl Pages {
    pub(super) fn echo_hero(&self, e: &Echo, f: &Field, mode: Mode, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let st = stage(cw, e.mo.vh);
        let b = e.enter_beat();
        let enter_t = if e.mo.on { e.mo.enter } else { 1e4 };
        let main = e.main;
        let provider = self.echo_provider();
        let sec = self.home.sections.get(main);
        let tracks = sec.map(|s| s.tracks.clone()).unwrap_or_else(|| Arc::from(Vec::new()));
        let in_main = tracks.iter().any(|t| self.echo_current(t));
        let music = mode == Mode::Ready && e.playing && in_main;
        let (_, probe, _) = seen("se-seen-hero", &e.mo, (music && twilight_ui::nova::ambient()) || mode == Mode::Loading, w, cx);

        // Pointer over the field: it lights the date's dots and tilts the stack.
        let pointer = w.use_keyed_state("se-hero-pointer", cx, |_, _| Rc::new(Cell::new(None::<(f32, f32)>))).read(cx).clone();
        let (field_hover, fhv) = hover("se-hv-hero", &e.mo, w, cx);
        let origin = w.use_keyed_state("se-hero-origin", cx, |_, _| Rc::new(Cell::new((0f32, 0f32)))).read(cx).clone();
        let (ox, oy) = origin.get();
        let tilt = pointer
            .get()
            .map(|(x, y)| {
                let field_h = if st.wide { st.h } else { st.h + 220. };
                (((x - ox) / cw - 0.5) * 2. * fhv, ((y - oy) / field_h - 0.5) * 2. * fhv)
            })
            .unwrap_or((0., 0.));

        // The stack: who is in front, and how far through a turn it is.
        let n = e.items.len();
        let ready = mode == Mode::Ready && n > 0;
        let g = if ready { st.g.min(n - 1) } else { st.g };
        let (from, since) = if ready {
            let front = e.front;
            w.use_keyed_state("se-deck", cx, |_, _| Deck { front, from: front, at: Instant::now() }).update(cx, |s, _| {
                if s.front != front {
                    s.from = s.front;
                    s.front = front;
                    s.at = Instant::now();
                }
                (s.from % n, s.at.elapsed().as_secs_f32())
            })
        } else {
            (0, 1e4)
        };
        let mut d = if ready { (e.front + n - from) % n } else { 0 };
        let turn = if e.mo.on { cubic_io(since / TURN_SECS) } else { 1. };
        if turn >= 1. || d + g + 1 > n || d > 3 {
            d = 0;
        } else {
            e.mo.want.set(true);
        }
        let fan = b.out(0.25, 1.1);

        // Hover on the proofs behind the front lifts them; a click brings one forward.
        let mut lifts = [0f32; 4];
        let mut ghosts = Vec::new();
        if ready {
            for k in 1..=g {
                let (state, hv) = hover(format!("se-hv-ghost-{k}"), &e.mo, w, cx);
                lifts[k] = hv;
                ghosts.push((k, state));
            }
        }
        let (front_state, front_hv) = hover("se-hv-front", &e.mo, w, cx);

        let spot = spot_screen();
        let mut plates = Vec::new();
        let mut images: Vec<(f32, f32, f32, f32, f32, String, Option<String>)> = Vec::new();
        let dense = st.s * w.scale_factor() > 500.;
        for j in -(d as i32)..=g as i32 {
            let p = j as f32 + d as f32 * (1. - turn);
            let pe = p * if p > 0. { fan } else { 1. };
            let (mut left, mut top, side, alpha) = layer(&st, g, pe);
            let lift: f32 = (1..=g).map(|k| lifts[k] * (1. - (pe - k as f32).abs()).max(0.)).sum();
            left += tilt.0 * pe.max(0.) * 5.;
            top += tilt.1 * pe.max(0.) * 3. - 8. * lift;
            let ink = mix(f.ink, f.ink2, ((pe - 1.) / 2.).clamp(0., 1.));
            let (screen, covered) = if ready {
                let item = &e.items[(e.front as i32 + j).rem_euclid(n as i32) as usize];
                let info = cover_info(&item.url, w, cx).ok();
                let screen = info.as_ref().and_then(|i| i.screen.clone()).unwrap_or_else(|| spot.clone());
                if p < 1. {
                    let shown = if p < 0. { alpha } else { cubic_io(1. - p) };
                    // On a dense screen the front outgrows its picture, and the original goes on top.
                    let sharp = tracks.get(item.ix).filter(|_| dense).and_then(|t| large_cover(self, t, twilight_core::ArtworkSize::Scene)).filter(|u| *u != item.url);
                    images.push((p, left, top, side, shown, item.url.clone(), sharp));
                }
                (screen, info.is_some() && p.abs() < 0.01)
            } else {
                (spot.clone(), false)
            };
            plates.push(Plate { p: pe, left, top, side, alpha, screen, ink, covered });
        }
        plates.sort_by(|a, b| b.p.total_cmp(&a.p));
        images.sort_by(|a, b| b.0.total_cmp(&a.0));
        let breathe = if music && e.mo.on && twilight_ui::nova::ambient() {
            0.09
        } else if mode == Mode::Loading && e.mo.on {
            e.mo.want.set(true);
            0.22
        } else {
            0.
        };
        let print = Print {
            wave: if e.mo.on { ramp(enter_t, 0.35, 1.5) } else { 1. },
            clock: e.mo.clock,
            breathe,
            invert: !f.light,
            front: st.s,
            bg: f.bg,
            plate: f.plate,
            pitch: if st.wide { 7. } else { 6. },
            radius: if st.wide { 18. } else { 16. },
        };
        let origin_probe = origin.clone();
        let stack = canvas(
            move |b, _, _| origin_probe.set((b.origin.x.as_f32(), b.origin.y.as_f32())),
            move |b, _, w, _| paint_stack(w, b.origin, &plates, print),
        )
        .absolute()
        .inset_0();

        let mut field = div()
            .id("se-hero")
            .relative()
            .w(px(cw))
            .rounded(px(st.r))
            .overflow_hidden()
            .bg(f.bg)
            .when(st.wide, |d| d.h(px(st.h)))
            .on_hover({
                let track = track_hover(&field_hover);
                let pause = cx.listener(|s, over: &bool, _, cx| s.hover_collage(*over, cx));
                move |over, w, cx| {
                    track(over, w, cx);
                    pause(over, w, cx);
                }
            })
            .on_mouse_move({
                let pointer = pointer.clone();
                move |ev: &MouseMoveEvent, w, _| {
                    pointer.set(Some((ev.position.x.as_f32(), ev.position.y.as_f32())));
                    w.refresh();
                }
            })
            .child(probe)
            .child(stack);

        // Front and incoming covers develop from their proofs into the image.
        let radius = if st.wide { 18. } else { 16. };
        for (p, left, top, side, shown, url, sharp) in images {
            if shown <= 0.01 {
                continue;
            }
            let lift = if p.abs() < 0.01 { 1. + 0.025 * front_hv } else { 1. };
            let r = radius * side / st.s;
            let el = div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .size(px(side))
                .rounded(px(r))
                .overflow_hidden()
                .opacity(shown)
                .children([Some(url), sharp].into_iter().flatten().map(|u| img(twilight_ui::resolve_image_source(&u)).absolute().inset_0().size_full().rounded(px(r)).object_fit(ObjectFit::Cover)));
            field = field.child(posed(el, lift, 0., 0.));
        }

        // Click targets: the front plays its song, a proof behind brings itself forward.
        if ready {
            let item = e.items[e.front].clone();
            let ix = item.ix;
            let current = tracks.get(ix).is_some_and(|t| self.echo_current(t));
            let disc_side = (st.s * 0.22).clamp(52., 68.);
            let target = div()
                .id("legacy-stage-open")
                .role(Role::Button)
                .aria_label(format!("播放 {}", item.title))
                .focusable()
                .tab_index(0)
                .focus_visible(|d| d.border_2().border_color(f.text))
                .absolute()
                .left(px(st.x))
                .top(px(st.y))
                .size(px(st.s))
                .rounded(px(radius))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .on_hover(track_hover(&front_state))
                .on_click(cx.listener(move |s, _, _, cx| s.play(main, ix, false, cx)))
                .child(div().absolute().inset_0().rounded(px(radius)).bg(hex(0x000000).opacity(0.3 * front_hv)))
                .child(posed(
                    div()
                        .size(px(disc_side))
                        .rounded_full()
                        .bg(f.pill)
                        .opacity(front_hv)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().pl(px(disc_side * 0.06)).child(play_mark(f.on_pill, disc_side * 0.34))),
                    0.82 + 0.18 * front_hv,
                    0.,
                    0.,
                ));
            field = field.child(audit("legacy-stage-open", target).absolute().inset_0());
            for (k, gs) in ghosts {
                let (l, t, side, _) = layer(&st, g, k as f32);
                let (nl, ..) = layer(&st, g, k as f32 - 1.);
                let item = &e.items[(e.front + k) % n];
                let id = format!("se-ghost-{k}");
                let strip = div()
                    .id(SharedString::from(id))
                    .role(Role::Button)
                    .aria_label(format!("翻到 {}", item.title))
                    .absolute()
                    .left(px(l - GAP))
                    .top(px(t))
                    .w(px((nl - l).max(8.)))
                    .h(px(side))
                    .cursor_pointer()
                    .on_hover(track_hover(&gs))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.collage = s.collage.wrapping_add(3 * k);
                        cx.notify()
                    }));
                field = field.child(strip);
            }

            // Caption under the front: its place in the stack, title and artist, crossfading
            // half way through a turn.
            let k_in = b.out(0.7, 0.8);
            let old = &e.items[from];
            let (shown, a) = if d > 0 && turn < 0.5 { (old, 1. - turn * 2.) } else { (&item, if d > 0 { turn * 2. - 1. } else { 1. }) };
            let pos = e.items.iter().position(|i| i.ix == shown.ix).unwrap_or(0);
            let lead = figure(12., FontWeight::SEMIBOLD)
                .text_color(if current && shown.ix == ix { f.text } else { f.soft })
                .child(format!("{:02} / {:02}", pos + 1, n));
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .opacity(a)
                .child(div().flex_shrink_0().child(lead))
                .child(hei(13., FontWeight::BOLD).line_height(px(20.)).text_color(f.text).truncate().min_w_0().flex_shrink_0().max_w(px(st.s * 0.6)).child(shown.title.clone()));
            if !shown.artist.is_empty() {
                line = line.child(
                    hei(13., FontWeight::MEDIUM)
                        .line_height(px(20.))
                        .text_color(f.soft)
                        .truncate()
                        .min_w_0().flex_1()
                        .child(shown.artist.clone()),
                );
            }
            let caption = div().absolute().left(px(st.x)).top(px(st.y + st.s + 14.)).w(px(st.s)).child(rise(line, k_in, 8.));
            field = field.child(caption);
        }

        // Copy: the date in dots, the title, a line about today, and what to do.
        let date = visual_date();
        let day = date.day();
        let live = music;
        let glow = fhv;
        let dots = {
            let pointer = pointer.clone();
            let (text, faint, soft, q, clock) = (f.text, f.faint, f.soft, st.q, e.mo.loop_clock());
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let o = b.origin;
                    let near_of = |x: f32, y: f32| {
                        pointer
                            .get()
                            .map(|(px_, py_)| {
                                let dd = ((px_ - o.x.as_f32() - x).powi(2) + (py_ - o.y.as_f32() - y).powi(2)).sqrt();
                                let t = (1. - dd / 72.).max(0.);
                                t * t * (3. - 2. * t)
                            })
                            .unwrap_or(0.)
                            * glow
                    };
                    for row in 0..7 {
                        for col in 0..11 {
                            let (x, y) = ((col as f32 + 0.5) * q, (row as f32 + 0.5) * q);
                            let near = near_of(x, y);
                            if lit(day, col, row) {
                                let k = back(ramp(enter_t, 0.15 + col as f32 * 0.045 + row as f32 * 0.018, 0.5));
                                let swell = if live { 1. + 0.12 * (clock * 3.2 - col as f32 * 0.55).sin() } else { 1. };
                                disc(w, o, x, y, 0.42 * q * k * swell * (1. + 0.16 * near), text);
                            } else {
                                let k = ramp(enter_t, 0.1 + (col + row) as f32 * 0.02, 0.4);
                                disc(w, o, x, y, (0.1 + 0.17 * near) * q * k, mix(faint, soft, near));
                            }
                        }
                    }
                },
            )
            .w(px(11. * st.q))
            .h(px(7. * st.q))
            .flex_shrink_0()
        };
        let (title, desc) = match mode {
            Mode::Ready => {
                let title = sec.map(|s| s.definition.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "今日推荐".into());
                let minutes = tracks.iter().filter_map(|t| t["duration"].as_f64()).sum::<f64>() / 60.;
                let made = if minutes > 0. {
                    format!("今天为你挑了 {} 首，约 {}。", tracks.len(), duration_words(minutes, false))
                } else {
                    format!("今天为你挑了 {} 首。", tracks.len())
                };
                (title, sec.and_then(|s| s.definition.description.clone()).filter(|d| !d.trim().is_empty()).unwrap_or(made))
            }
            Mode::Empty => (
                sec.map(|s| s.definition.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "今日推荐".into()),
                "今天的推荐还在路上，稍后再来看看。".into(),
            ),
            Mode::Locked => ("登录，开启今日推荐".into(), format!("{}后，这里每天都会为你准备一份新的推荐。", joined("登录", &provider))),
            Mode::Loading => ("正在准备今天的推荐".into(), format!("{}的歌正在路上。", joined("来自", &provider))),
        };
        let sizes: &[f32] = if st.wide { &[44., 40., 36., 32.] } else { &[34., 30., 26.] };
        let tsize = headline_size(&title, st.text_w, sizes);
        let title_el = hei(tsize, FontWeight::BOLD)
            .line_height(px((tsize * twilight_ui::nova::leading(1.22)).round()))
            .text_color(f.text)
            .line_clamp(2)
            .child(title);
        let desc_el = hei(15., FontWeight::MEDIUM).line_height(px(24.)).text_color(f.soft).line_clamp(2).child(desc);
        let mut actions = div().flex().items_center().gap(px(22.)).flex_wrap();
        match mode {
            Mode::Ready => {
                actions = actions
                    .child(pill(e, "disc-hero-play", "播放全部", f.pill, f.on_pill, true, Box::new(cx.listener(move |s, _, _, cx| s.play(main, 0, false, cx))), w, cx))
                    .child(field_link(e, f, "disc-hero-open", "查看全部", Box::new(cx.listener(move |s, _, _, cx| s.section(main, cx))), w, cx));
            }
            Mode::Locked => {
                let label = joined("登录", &provider);
                actions = actions.child(pill(e, "disc-login", &label, f.pill, f.on_pill, false, Box::new(cx.listener(|s, _, _, _| s.login())), w, cx));
            }
            Mode::Empty | Mode::Loading => {}
        }
        let has_actions = matches!(mode, Mode::Ready | Mode::Locked);
        let month = month_cn(date.month());
        let week = weekday_cn(date.weekday().num_days_from_sunday());

        if st.wide {
            let calendar = div()
                .flex()
                .items_end()
                .gap(px(16.))
                .child(dots)
                .child(rise(
                    col()
                        .gap(px(2.))
                        .mb(px(-3.))
                        .child(hei(16., FontWeight::BOLD).line_height(px(22.)).text_color(f.text).child(month))
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(f.soft).child(week)),
                    b.out(0.5, 0.8),
                    8.,
                ));
            let copy = col()
                .absolute()
                .left(px(st.pad))
                .top(px(st.pad))
                .w(px(st.text_w))
                .h(px(st.h - 2. * st.pad))
                .justify_between()
                .child(calendar)
                .child(
                    col()
                        .gap(px(26.))
                        .child(col().gap(px(12.)).child(rise(title_el, b.out(0.3, 0.9), 18.)).child(rise(desc_el, b.out(0.4, 0.9), 14.)))
                        .when(has_actions, |d| d.child(rise(actions, b.out(0.5, 0.9), 12.))),
                );
            field = field.child(copy);
        } else {
            let calendar = col()
                .absolute()
                .left(px(st.pad))
                .top(px(st.pad))
                .gap(px(10.))
                .child(dots)
                .child(rise(
                    hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(f.soft).whitespace_nowrap().child(format!("{month} · {week}")),
                    b.out(0.5, 0.8),
                    8.,
                ));
            let copy = col()
                .w_full()
                .px(px(st.pad))
                .pb(px(st.pad + 4.))
                .gap(px(10.))
                .child(div().h(px(st.h + 6.)))
                .child(rise(title_el, b.out(0.3, 0.9), 18.))
                .child(rise(desc_el, b.out(0.4, 0.9), 14.))
                .when(has_actions, |d| d.child(rise(actions.mt(px(14.)), b.out(0.5, 0.9), 12.)));
            field = field.child(calendar).child(copy);
        }

        let k0 = b.out(0., 0.9);
        audit("disc-hero", posed(field.opacity(k0), 0.985 + 0.015 * k0, 0., 18. * (1. - k0))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_matrix_draws_two_digits() {
        // "12": a one with its flag and base, then a two.
        let lit_cols = |row: usize| (0..11).filter(|c| lit(12, *c, row)).collect::<Vec<_>>();
        assert_eq!(lit_cols(0), vec![2, 7, 8, 9]);
        assert_eq!(lit_cols(6), vec![1, 2, 3, 6, 7, 8, 9, 10]);
        // The middle column is always blank, and single days keep a leading zero.
        assert!((0..7).all(|r| !lit(28, 5, r)));
        assert!(lit(7, 2, 0) && lit(7, 6, 0) && lit(7, 10, 0));
        // Every digit lights something in every row, so no digit reads as two.
        for d in 0..10 {
            assert!((0..7).all(|r| (0..5).any(|c| DIGITS[d][r] >> (4 - c) & 1 == 1)), "digit {d}");
        }
    }

    #[test]
    fn wide_stage_keeps_the_stack_clear_of_the_copy() {
        for cw in [820., 960., 1100., 1312.] {
            for vh in [700., 900., 1200.] {
                let st = stage(cw, vh);
                assert!(st.wide);
                let (left, ..) = layer(&st, st.g, st.g as f32);
                assert!(left >= st.pad + st.text_w + 39., "cw {cw} vh {vh}: stack at {left}");
                assert!(st.y + st.s + 40. <= st.h, "caption fits under the cover");
                assert!(st.g >= 1, "cw {cw}: no proofs");
            }
        }
    }

    #[test]
    fn stacked_stage_keeps_the_stack_clear_of_the_date() {
        for cw in [280., 360., 480., 640., 819.] {
            let st = stage(cw, 800.);
            assert!(!st.wide);
            let (left, ..) = layer(&st, st.g, st.g as f32);
            assert!(left >= st.pad + 11. * st.q, "cw {cw}: stack at {left}, date to {}", st.pad + 11. * st.q);
            assert!(st.x + st.s <= cw - st.pad + 0.01);
        }
    }

    #[test]
    fn slots_shrink_and_stay_bottom_aligned() {
        let st = stage(1200., 900.);
        let mut last = (f32::MAX, f32::MAX);
        for k in 0..=st.g {
            let (left, top, side, alpha) = layer(&st, st.g, k as f32);
            assert!((top + side - (st.y + st.s)).abs() < 0.01);
            assert!(left < last.0 && side < last.1);
            assert_eq!(alpha, 1.);
            last = (left, side);
        }
        // Dealt off to the right and fading; the next slot behind fades in.
        let (left, _, _, alpha) = layer(&st, st.g, -0.5);
        assert!(left > st.x && (alpha - 0.5).abs() < 1e-4);
        let (.., alpha) = layer(&st, st.g, st.g as f32 + 0.25);
        assert!((alpha - 0.75).abs() < 1e-4);
    }
}
