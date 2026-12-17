//! Echo artist profile: the profile in the language of the Echo pages.
//!
//! The page opens on a card in the artist's own colour, taken from the portrait or, without
//! one, from their first album, with rounded corners like the genre poster. Its colour runs
//! from a deep tone under the words to a second hue under the portrait, where a soft light
//! glows. The portrait sits in a round window and its tones are printed outwards around it as
//! rings of halftone dots, an echo of the face; beyond them a finer screen carries the rim's
//! tones out across the card, thinning as it goes. While the artist is playing the rings turn
//! against each other, pulses run out through them and the screen, and thin ripples spread
//! across the card. Beside it stand the name, figures that count up, what is playing and the
//! actions. Along the card's foot runs the tab rail: a pill slides between the sections with
//! its leading edge ahead of its trailing one.
//!
//! Below, on the page's own paper: the manager when it is open, the biography with the
//! collection's facts beside it, and the albums as sleeves with their records peeking out,
//! the one playing turning.
//!
//! Every id, focus handle, keyboard gesture, ARIA label, signal and audit record of the classic
//! view is kept, so the probes, keyboard navigation and the editors keep working. Motion is
//! derived from time during render, and frames are only requested while something moves.

use super::layout::{pre_line, tab_signal};
use super::*;
use gpui::{
    Anchor, BoxShadow, Bounds, ColorSpace, Corners, FocusHandle, ImageSource, Stateful, WeakEntity, anchored, canvas,
    deferred, fill, linear_color_stop, linear_gradient, point, relative, size,
};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Instant;
use twilight_pages::local_pages::echo_kit::{
    Beat, CoverInfo, EchoHost, Field, Kit, Mo, Screen, TONE_SECS, arc_pts, arrow, back as overshoot, blend_hues,
    chevron_mark, circle_pts, clear_of_corners, color_field, cover_info, cubic_io, dot, expo, figure, fill_polys, glide, glyph,
    grouped, headline_size, hei, hex, hover, hue_set, initial, jacket, mix, palette_of, play_pause_mark, posed, rise,
    screen_of, share_hues, shared_hues, stroke_line, text_width, tone, track_hover,
};

/// The card and the content below stop at this width, like the album page.
const MAX_W: f32 = 1440.;
/// The card's corners, as the genre poster's.
const RADIUS: f32 = 28.;
const TITLES: [&str; 5] = ["概览", "专辑", "歌曲", "参与作品", "人物身份"];
/// Rings of dots around the portrait, and ripples beyond them.
const RINGS: usize = 7;
const ECHOES: usize = 9;
const SCOPE_NOTE: &str = "未识别时，可在“人物身份”中核对当前条目，再更新资料。资料源没有收录的人物可手动设置图片和介绍；无公开照片的乐团保留人物占位。";

type Act = Rc<dyn Fn(&mut Window, &mut App)>;
/// The previous screen, the current one and how far the morph between them has got.
type Screens = (Option<Rc<Screen>>, Option<Rc<Screen>>, f32);

#[derive(Clone, Copy)]
struct Look {
    k: Kit,
    f: Field,
    accent: Hsla,
    on_accent: Hsla,
    side: f32,
    cw: f32,
    wide: bool,
    /// The card's inner margin.
    pad: f32,
    /// The card's colour under the words and under the portrait.
    ground: (Hsla, Hsla),
}

/// What the card's backdrop draws around the portrait, which the stage measures as it lays out.
struct Backdrop {
    /// The portrait's centre in window coordinates, set while the stage prepaints.
    center: Rc<Cell<Option<(f32, f32)>>>,
    screens: Screens,
    seed: f32,
    r0: f32,
    pitch: f32,
    /// 0 to 1: the screen and the ripples spreading out as the card opens.
    grow: f32,
    spin: f32,
    live: f32,
    clock: f32,
}

/// Whether this artist is what is playing, eased.
struct Live {
    /// 0 to 1: the playing song is theirs, playing or paused.
    ours: f32,
    playing: bool,
    /// 0 to 1: theirs and playing.
    k: f32,
    /// Accumulated turn while playing, in radians.
    spin: f32,
    album: Option<String>,
}

/// The band's hues, crossfading when the portrait or an album gives better ones, and the
/// portrait's screen, morphing when it arrives or changes.
struct HueFade {
    artist: String,
    from: [[f32; 3]; 3],
    to: [[f32; 3]; 3],
    at: Instant,
    prev: Option<Rc<Screen>>,
    screen: Option<Rc<Screen>>,
    screen_at: Instant,
}

/// What the stage draws.
struct Stage {
    picture: Option<ImageSource>,
    screens: Screens,
    seed: f32,
    side: f32,
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

/// Seconds since `mark` last changed under `key`.
fn since(key: &'static str, mark: &str, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| (String::new(), Instant::now()));
    state.update(cx, |s, _| {
        if s.0 != mark {
            s.0 = mark.to_string();
            s.1 = Instant::now();
        }
        s.1.elapsed().as_secs_f32()
    })
}

/// A focus ring that keeps the layout box.
fn ring(color: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.5), inset: false }]
}

fn act(this: &WeakEntity<Profile>, f: impl Fn(&mut Profile, &mut Context<Profile>) + 'static) -> Act {
    let this = this.clone();
    Rc::new(move |_, cx| {
        let _ = this.update(cx, |s, cx| f(s, cx));
    })
}

fn emit(signal: &Arc<dyn Fn(Signal) + Send + Sync>, s: Signal) -> Act {
    let signal = signal.clone();
    Rc::new(move |_, _| signal(s.clone()))
}

/// A control with the classic view's id, a focus handle (`{id}-kbd`), Enter and Space, and a
/// click that skips the one GPUI synthesizes after the keys.
fn press(id: impl Into<SharedString>, enabled: bool, act: Act, w: &mut Window, cx: &mut App) -> Stateful<Div> {
    let id: SharedString = id.into();
    let el = div().id(id.clone());
    if !enabled {
        return el.aria_disabled(true).opacity(0.42);
    }
    let fh = w.use_keyed_state(SharedString::from(format!("{id}-kbd")), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let key_act = act.clone();
    el.track_focus(&fh)
        .tab_stop(true)
        .cursor_pointer()
        .on_key_down(move |e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                if !e.is_held {
                    key_act(w, cx);
                }
                cx.stop_propagation();
            }
        })
        .on_click(move |e, w, cx| {
            if !matches!(e, ClickEvent::Keyboard(_)) {
                act(w, cx);
            }
        })
}

/// Whether a song credited to `credit` is by `name`, alone or among others.
fn sings(credit: &str, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    let same = |p: &str| p.trim() == name || p.trim().eq_ignore_ascii_case(name);
    same(credit) || credit.split(['/', '、', ',', ';', '&', '，', '；']).any(same)
}

fn name_hash(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// A hue of the artist's own when nothing else gives one, steady for a name.
fn name_hue(name: &str) -> [f32; 3] {
    let a = (name_hash(name) % 3600) as f32 / 3600. * TAU;
    [0.62, 0.12 * a.cos(), 0.12 * a.sin()]
}

fn same(a: &Option<Rc<Screen>>, b: &Option<Rc<Screen>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

/// An open chevron pointing left or right.
fn side_chevron(color: Hsla, side: f32, right: bool, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (edge, tip) = if right { (side * 0.38, side * 0.64) } else { (side * 0.62, side * 0.36) };
            stroke_line(w, o, &[(edge, side * 0.2), (tip, side / 2.), (edge, side * 0.8)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A text control's label over a line that grows as it is pointed at.
fn underlined(text: impl Into<SharedString>, ink: Hsla, line: Hsla, k: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(ink).child(text.into()))
        .child(div().h(px(1.5)).w(relative(0.3 + 0.7 * k)).rounded_full().bg(line))
}

/// The face in the round window when there is no photo to show: the name's initial.
fn face(letter: &str, caption: &'static str, r0: f32, f: Field) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .bg(f.plate)
        .child(hei(r0 * 0.86, FontWeight::BOLD).line_height(px((r0 * 1.02).round())).text_color(f.text.opacity(0.92)).child(letter.to_string()))
        .child(hei(12.5, FontWeight::MEDIUM).text_color(f.soft).child(caption))
        .into_any_element()
}

/// One fact on a hairline: its name on the left, its value on the right.
fn fact(name: &'static str, value: impl IntoElement, k: &Kit) -> Div {
    div()
        .w_full()
        .py(px(14.))
        .flex()
        .items_baseline()
        .justify_between()
        .gap(px(16.))
        .border_b_1()
        .border_color(k.hair)
        .child(hei(13., FontWeight::MEDIUM).flex_shrink_0().text_color(k.mute).child(name))
        .child(value)
}

/// The first sentence of a biography to set large, and the rest.
fn split_lead(text: &str) -> (String, String) {
    let text = text.trim();
    if let Some((lead, rest)) = text.split_once('\n')
        && lead.chars().count() <= 160
    {
        return (lead.trim().to_string(), rest.trim().to_string());
    }
    let mut end = None;
    for (n, (i, c)) in text.char_indices().enumerate() {
        if n > 140 {
            break;
        }
        if matches!(c, '。' | '！' | '？') || (c == '.' && text[i + 1..].starts_with(' ')) {
            end = Some(i + c.len_utf8());
            break;
        }
    }
    match end {
        Some(e) if e < text.len() => (text[..e].trim().to_string(), text[e..].trim().to_string()),
        _ => (String::new(), text.to_string()),
    }
}

/// How much ink a ring dot takes: the portrait's tone at `theta` near its rim, or without a
/// portrait a soft pattern of the artist's own; morphing from the previous screen.
fn coverage(sc: &Screens, theta: f32, q: f32, i: usize, seed: f32, dark: bool) -> f32 {
    let fi = i as f32;
    let synth = (0.55 + 0.22 * (3. * theta + 0.7 * fi + seed).sin() + 0.16 * (5. * theta - 1.3 * fi + 2. * seed).sin()).clamp(0., 1.);
    let (u, v) = (0.5 + 0.5 * q * theta.cos(), 0.5 + 0.5 * q * theta.sin());
    let read = |s: &Option<Rc<Screen>>| s.as_ref().map_or(synth, |s| s.at(u, v, dark));
    let now = read(&sc.1);
    if sc.2 >= 1. {
        return now;
    }
    let was = read(&sc.0);
    was + (now - was) * cubic_io(sc.2)
}

/// Rings of halftone dots around the portrait. Each ring draws itself in with a small
/// overshoot; while playing the rings turn, alternately, and two pulses run outwards.
#[allow(clippy::too_many_arguments)]
fn paint_rings(
    w: &mut Window,
    o: (f32, f32),
    c: (f32, f32),
    r0: f32,
    pitch: f32,
    sc: &Screens,
    seed: f32,
    ents: &[f32; RINGS],
    spin: f32,
    live: f32,
    clock: f32,
    dark: bool,
    ink: Hsla,
    ink2: Hsla,
) {
    // The portrait shows the face; the rings only echo it.
    if !twilight_ui::nova::halftone() {
        return;
    }
    let pitch = twilight_ui::nova::pitch(pitch);
    for (i, e) in ents.iter().copied().enumerate() {
        if e <= 0. {
            continue;
        }
        let fi = i as f32;
        let t = fi / (RINGS - 1) as f32;
        let rr = r0 + pitch * (1.25 + fi) * (0.82 + 0.18 * overshoot(e));
        let n = ((TAU * rr / pitch).round() as usize).max(12);
        let q = 0.97 - 0.3 * t;
        let fade = 1. - 0.72 * t;
        let dir = if i % 2 == 0 { 1. } else { -1. };
        let turn = spin * dir * 0.16 / (1. + 0.35 * fi) + 0.37 * fi;
        let mut g = 0.;
        if live > 0.001 {
            for phase in [0., 0.5] {
                let p = (clock / 2.5 + phase).fract() * (RINGS as f32 + 2.) - 1.;
                g += (-(fi - p).powi(2) / 0.8).exp();
            }
            g *= live;
        }
        let color = mix(ink, ink2, (0.8 * g).min(1.));
        let grow = expo(e);
        for j in 0..n {
            let th = j as f32 / n as f32 * TAU;
            let cov = coverage(sc, th, q, i, seed, dark).clamp(0., 1.);
            let r = twilight_ui::nova::dot(pitch * 0.43 * cov.sqrt() * fade * grow * (1. + 0.55 * g));
            if r > 0.4 {
                let a = th + turn;
                let (x, y) = (c.0 + rr * a.cos(), c.1 + rr * a.sin());
                let d = px(r * 2.);
                w.paint_quad(fill(Bounds::new(point(px(o.0 + x - r), px(o.1 + y - r)), size(d, d)), color).corner_radii(px(r)));
            }
        }
    }
}

/// A closed outline cut where it would cross the card's rounded corners, which the card's
/// rectangular clip cannot hide: the runs that stay clear, and whether the whole outline does.
fn corner_runs(pts: &[(f32, f32)], card: (f32, f32)) -> Vec<(Vec<(f32, f32)>, bool)> {
    let clear = |p: (f32, f32)| clear_of_corners(p.0, p.1, 0.8, card.0, card.1, RADIUS);
    let Some(cut) = pts.iter().position(|p| !clear(*p)) else { return vec![(pts.to_vec(), true)] };
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for i in 1..=pts.len() {
        let p = pts[(cut + i) % pts.len()];
        if clear(p) {
            run.push(p);
        } else if run.len() >= 2 {
            runs.push((std::mem::take(&mut run), false));
        } else {
            run.clear();
        }
    }
    runs
}

/// Hairline ripples beyond the rings, fading outwards and drifting out while playing.
#[allow(clippy::too_many_arguments)]
fn paint_echoes(w: &mut Window, o: (f32, f32), card: (f32, f32), c: (f32, f32), start: f32, k: f32, drift: f32, color: Hsla) {
    if k <= 0.001 {
        return;
    }
    for i in 0..ECHOES {
        let x = i as f32 + drift;
        let r = start + 54. * x * (0.6 + 0.4 * k);
        let alpha = 0.1 * k * (1. - x / ECHOES as f32).max(0.) * (1.5 * x).min(1.);
        if alpha > 0.002 {
            let n = ((r * 0.6) as usize).clamp(180, 480);
            for (run, closed) in corner_runs(&circle_pts(c.0, c.1, r, n), card) {
                stroke_line(w, o, &run, closed, 1., color.opacity(alpha));
            }
        }
    }
}

/// A fine screen beyond the rings: the portrait's rim tones carried out across the card,
/// thinning as they go. It spreads outwards as the card opens, and while playing a swell
/// runs out through it.
#[allow(clippy::too_many_arguments)]
fn paint_halo(w: &mut Window, o: (f32, f32), card: (f32, f32), c: (f32, f32), rin: f32, span: f32, pitch: f32, bd: &Backdrop, dark: bool, ink: Hsla) {
    if bd.grow <= 0.001 || span < pitch || !twilight_ui::nova::halftone() {
        return;
    }
    let rout = rin + span;
    let step = pitch * 0.866;
    let (y0, y1) = ((c.1 - rout).max(0.), (c.1 + rout).min(card.1));
    let (x0, x1) = ((c.0 - rout).max(0.), (c.0 + rout).min(card.0));
    // The grid is fixed to the card, so it holds still under everything that moves.
    let first = (y0 / step).floor() as usize;
    for row in first.. {
        let y = (row as f32 + 0.5) * step;
        if y > y1 {
            break;
        }
        let shift = if row % 2 == 1 { pitch * 0.5 } else { 0. };
        let mut x = (x0 / pitch).floor() * pitch + shift + pitch * 0.5;
        while x <= x1 {
            let (dx, dy) = (x - c.0, y - c.1);
            let d = (dx * dx + dy * dy).sqrt();
            if d > rin && d < rout {
                let t = (d - rin) / span;
                let fall = (1. - t).powi(2) * (t / 0.1).min(1.);
                let spread = expo(bd.grow * 1.7 - t * 0.7);
                let swell = 1. + 0.45 * bd.live * ((bd.clock * 2.6 - d / 26.).sin() * 0.5 + 0.5);
                let cov = coverage(&bd.screens, dy.atan2(dx), 0.98, RINGS, bd.seed, dark).clamp(0., 1.);
                let r = twilight_ui::nova::dot(pitch * 0.36 * cov.sqrt() * fall * spread * swell);
                if r >= 0.35 && clear_of_corners(x, y, r, card.0, card.1, RADIUS) {
                    let side = px(r * 2.);
                    w.paint_quad(fill(Bounds::new(point(px(o.0 + x - r), px(o.1 + y - r)), size(side, side)), ink).corner_radii(px(r)));
                }
            }
            x += pitch;
        }
    }
}

/// A soft light: a disc blurred far beyond its edge.
fn paint_glow(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, blur: f32, color: Hsla) {
    if color.a <= 0.002 || r <= 0. {
        return;
    }
    let bounds = Bounds::new(point(px(o.0 + c.0 - r), px(o.1 + c.1 - r)), size(px(r * 2.), px(r * 2.)));
    let light = BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(blur), spread_radius: px(0.), inset: false };
    w.paint_drop_shadows(bounds, Corners::all(px(r)), &[light]);
}

/// The record behind an album's sleeve; the label's two halves show the turn.
fn paint_disc(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, angle: f32, label: (Hsla, Hsla)) {
    let body = hex(0x141417);
    dot(w, o, c, r, body);
    let fine = hex(0xffffff).opacity(0.045);
    let mut g = r * 0.94;
    while g > r * 0.42 {
        stroke_line(w, o, &circle_pts(c.0, c.1, g, 96), true, 0.6, fine);
        g -= 3.;
    }
    stroke_line(w, o, &circle_pts(c.0, c.1, r - 0.8, 128), true, 1.2, hex(0xffffff).opacity(0.07));
    let sheen = hex(0xffffff).opacity(0.07);
    for base in [-2.25_f32, -2.25 + PI] {
        let mut p = vec![c];
        p.extend(arc_pts(c.0, c.1, r * 0.96, base - 0.28, base + 0.28));
        fill_polys(w, o, &[p], sheen);
    }
    let lr = r * 0.36;
    dot(w, o, c, lr, label.0);
    let mut half = vec![c];
    half.extend(arc_pts(c.0, c.1, lr, angle, angle + PI));
    fill_polys(w, o, &[half], label.1);
    dot(w, o, c, (r * 0.035).max(2.), body);
}

/// The hand-set portrait's hues and screen, decoded once per image.
fn manual_info(src: &ImageSource, w: &mut Window, cx: &mut App) -> Result<Rc<CoverInfo>, ()> {
    let cache = w.use_keyed_state("ape-manual-info", cx, |_, _| None::<(usize, Rc<CoverInfo>)>);
    let image = match src.use_data(None, w, cx) {
        None => return Err(()),
        Some(Err(_)) => return Ok(Rc::new(CoverInfo { hues: Vec::new(), screen: None })),
        Some(Ok(image)) => image,
    };
    let key = Arc::as_ptr(&image) as usize;
    if let Some((k, info)) = cache.read(cx).as_ref()
        && *k == key
    {
        return Ok(info.clone());
    }
    let info = Rc::new(match image.as_bytes(0) {
        Some(bytes) => {
            let s = image.size(0);
            let (wd, ht) = (s.width.0 as usize, s.height.0 as usize);
            CoverInfo { hues: palette_of(bytes, wd, ht).unwrap_or_default(), screen: screen_of(bytes, wd, ht).map(Rc::new) }
        }
        None => CoverInfo { hues: Vec::new(), screen: None },
    });
    cache.update(cx, |s, _| *s = Some((key, info.clone())));
    Ok(info)
}

impl Profile {
    /// The whole profile in the Echo language, when the local pages draw Echo.
    pub(super) fn echo_view(&self, host: EchoHost, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(a) = self.artist.clone() else { return div().into_any_element() };
        let k = Kit::new(w, cx);
        let on = host.motion && !cx.reduce_motion();
        let pace = twilight_ui::nova::pace();
        let clock = w.use_keyed_state("ape-clock", cx, |_, _| Instant::now()).read(cx).elapsed().as_secs_f32() * pace;
        let enter = since("ape-enter", &a.id, w, cx);
        let enter = if on && twilight_ui::nova::entrance() { enter * pace } else { 100. };
        let mo = Mo { on, enter, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };

        // The width the page gives the profile, measured last frame.
        let measured = w.use_keyed_state("ape-width", cx, |_, _| Rc::new(Cell::new(0f32))).read(cx).clone();
        let full = if measured.get() > 1. {
            measured.get()
        } else {
            let b = self.host_scroll.bounds().size.width.as_f32();
            if b > 1. { b } else { w.viewport_size().width.as_f32() * 0.8 }
        };
        let host_w = (full - 10.).max(0.);
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(24., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(MAX_W)) - side * 2.).max(280.);

        // What is playing, when it is theirs.
        let ours = host.playing.as_ref().is_some_and(|(artist, _)| sings(artist, &a.name));
        let playing = ours && host.is_playing;
        let ours_k = glide("ape-ours", if ours { 1. } else { 0. }, 0.6, &mo, w, cx);
        let live_k = glide("ape-live", if playing { 1. } else { 0. }, 1.4, &mo, w, cx);
        let spin = w.use_keyed_state("ape-spin", cx, |_, _| (Instant::now(), 0f32)).update(cx, |s, _| {
            let dt = s.0.elapsed().as_secs_f32().min(0.1);
            s.0 = Instant::now();
            if twilight_ui::nova::ambient() {
                s.1 += dt * live_k * 2.2 * pace;
            }
            s.1
        });
        if on && live_k > 0.001 && twilight_ui::nova::ambient() && -self.host_scroll.offset().y.as_f32() < 2400. {
            mo.want.set(true);
        }
        let live = Live {
            ours: ours_k,
            playing,
            k: live_k,
            spin,
            album: host.playing.as_ref().filter(|_| ours).map(|(_, album)| album.clone()),
        };

        // The portrait, and what it is made of.
        let data = self.doc.as_ref().map(|d| &d.data).unwrap_or(&Value::Null);
        let reference = self.doc.as_ref().and_then(|d| d.photo.as_deref());
        let (picture, info) = match reference {
            Some(r) if r.starts_with("data:") => match self.manual_photo.clone() {
                Some(src) => {
                    let info = manual_info(&src, w, cx);
                    (Some(src), Some(info))
                }
                None => (None, None),
            },
            Some(r) => match self.rt.as_ref().and_then(|rt| rt.artwork().observe(r, twilight_core::ArtworkSize::Full)).map(|u| u.to_string()) {
                Some(url) => {
                    let info = cover_info(&url, w, cx);
                    (Some(twilight_ui::resolve_image_source(&url)), Some(info))
                }
                None => (None, None),
            },
            None => (None, None),
        };

        // The band's hues: the portrait's, else the first album's, else the name's own.
        let seed_hue = name_hue(&a.name);
        let name_set = hue_set(&[seed_hue], seed_hue);
        let covers = self.album_covers(w, cx);
        let first_cover = {
            let id = a.id.clone();
            w.use_keyed_state("ape-hue-src", cx, |_, _| (String::new(), None::<String>)).update(cx, |s, _| {
                if s.0 != id {
                    s.0 = id.clone();
                    s.1 = None;
                }
                if s.1.is_none() {
                    s.1 = covers.iter().flatten().next().cloned();
                }
                s.1.clone()
            })
        };
        let pending = matches!(info, Some(Err(()))) || (self.doc.is_none() && self.busy);
        let photo_hues = match &info {
            Some(Ok(i)) if !i.hues.is_empty() => Some(hue_set(&i.hues, seed_hue)),
            _ => None,
        };
        let target = if pending {
            None
        } else if photo_hues.is_some() {
            photo_hues
        } else {
            match &first_cover {
                Some(url) => match cover_info(url, w, cx) {
                    Ok(i) if !i.hues.is_empty() => Some(hue_set(&i.hues, seed_hue)),
                    Ok(_) => Some(name_set),
                    Err(()) => None,
                },
                None if self.sections.loading && self.sections.page.is_null() => None,
                None => Some(name_set),
            }
        };
        let screen: Option<Option<Rc<Screen>>> = match &info {
            Some(Ok(i)) => Some(i.screen.clone()),
            Some(Err(())) => None,
            None => (!pending).then_some(None),
        };
        let seed = shared_hues(&a.id).unwrap_or(name_set);
        let id = a.id.clone();
        let fade = w.use_keyed_state("ape-tone", cx, move |_, _| HueFade {
            artist: String::new(),
            from: seed,
            to: seed,
            at: Instant::now(),
            prev: None,
            screen: None,
            screen_at: Instant::now(),
        });
        let (hues, screens, settled, moving) = fade.update(cx, |s, _| {
            let sample = |s: &HueFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if s.artist != id {
                s.artist = id.clone();
                s.from = seed;
                s.to = seed;
                s.prev = None;
                s.screen = None;
                s.screen_at = Instant::now();
            }
            if let Some(t) = target
                && t != s.to
            {
                s.from = if on { sample(s) } else { t };
                s.to = t;
                s.at = Instant::now();
            }
            if let Some(next) = &screen
                && !same(next, &s.screen)
            {
                s.prev = s.screen.take();
                s.screen = next.clone();
                s.screen_at = Instant::now();
            }
            let morph = if on { s.screen_at.elapsed().as_secs_f32().min(1.) } else { 1. };
            let moving = on && ((s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to) || morph < 1.);
            (if on { sample(s) } else { s.to }, (s.prev.clone(), s.screen.clone(), morph), s.to, moving)
        });
        if moving {
            mo.want.set(true);
        }
        // The songs below the band, drawn by the page, take the same tone.
        share_hues(&a.id, settled);
        let tn = tone(hues, k.page, k.dark);
        let f = color_field(hues, k.dark);
        let wide = cw >= 820.;
        let pad = if wide { (cw * 0.034).clamp(32., 48.) } else { 22. };
        // Deeper under the words, so they read, and turning to the second hue under the portrait.
        let ground = if f.light {
            (mix(f.bg, hex(0xffffff), 0.34), mix(f.bg, f.ink2, 0.16))
        } else {
            (mix(f.bg, f.on_pill, 0.3), mix(f.bg, f.ink2, 0.22))
        };
        let lk = Look { k, f, accent: tn.accent, on_accent: tn.on_accent, side, cw, wide, pad, ground };

        let inner = cw - pad * 2.;
        let stage = Stage {
            picture,
            screens,
            seed: (name_hash(&a.name) % 1000) as f32 / 1000. * TAU,
            side: if wide { twilight_ui::nova::tile((inner * 0.27).clamp(250., 340.)) } else { (inner * 0.72).clamp(200., 280.) },
        };
        let band = self.echo_band(&a, data, &lk, &mo, &live, stage, w, cx);
        let below = self.echo_below(&a, data, &lk, &mo, &live, w, cx);
        let cell = measured.clone();
        let root = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .font_family(twilight_ui::nova::hei())
            .on_children_prepainted(move |b, w, _| {
                if let Some(first) = b.first() {
                    let v = first.size.width.as_f32();
                    if (v - cell.get()).abs() > 0.5 {
                        cell.set(v);
                        w.refresh();
                    }
                }
            })
            .child(band)
            .children(below);
        mo.schedule(w);
        root.into_any_element()
    }

    /// The albums' covers as the shelf resolves them, cached while the page is the same.
    fn album_covers(&self, w: &mut Window, cx: &mut App) -> Rc<Vec<Option<String>>> {
        let rows = self.sections.page["items"].as_array().map(Vec::as_slice).unwrap_or_default();
        let key = rows.iter().map(|r| r["cover"].as_str().unwrap_or("")).collect::<Vec<_>>().join("\u{1f}");
        let state = w.use_keyed_state("ape-covers", cx, |_, _| (String::from("\u{0}"), Rc::new(Vec::<Option<String>>::new())));
        if state.read(cx).0 == key {
            return state.read(cx).1.clone();
        }
        let resolver = self.rt.as_ref().map(|r| crate::library_projection::CoverResolver::new(r));
        let list = Rc::new(rows.iter().map(|r| resolver.as_ref().and_then(|c| c.resolve(r["cover"].as_str()))).collect::<Vec<_>>());
        state.update(cx, |s, _| *s = (key, list.clone()));
        list
    }

    // -----------------------------------------------------------------------------------------
    // The band
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn echo_band(&self, a: &ArtistContext, data: &Value, lk: &Look, mo: &Mo, live: &Live, stage: Stage, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { f, side, cw, wide, pad, ground, .. } = *lk;
        let b = mo.beat(Some(mo.enter));
        let s = stage.side;
        let gap = 56.;
        let words_w = if wide { cw - pad * 2. - s - gap } else { cw - pad * 2. };
        let (stage, backdrop) = self.echo_stage(data, lk, mo, &b, live, stage, w, cx);
        let words = self.echo_words(a, data, lk, mo, &b, live, words_w, w, cx);
        let tabs = self.echo_tabs(lk, mo, &b, w, cx);
        let back = self.echo_back(lk, mo, &b, w, cx);
        // Wide, the portrait stands beside everything, centred on the card's height; the back
        // link heads the words and the tab rail closes them. Narrow, all of it stacks.
        let body = if wide {
            row()
                .items_stretch()
                .gap(px(gap))
                .child(
                    col()
                        .flex_1()
                        .justify_between()
                        .child(back)
                        .child(div().mt(px(26.)).child(audit("hero", words)))
                        .child(div().mt(px(32.)).child(tabs)),
                )
                .child(div().flex().items_center().child(stage))
        } else {
            col()
                .child(back)
                .child(audit("hero", col().items_center().child(div().mt(px(12.)).child(stage)).child(div().mt(px(36.)).w_full().child(words))))
                .child(div().mt(px(30.)).child(tabs))
        };
        let card = div()
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(linear_gradient(if wide { 100. } else { 160. }, linear_color_stop(ground.0, 0.), linear_color_stop(ground.1, 1.)).color_space(ColorSpace::Oklab))
            .text_color(f.text)
            .font_family(twilight_ui::nova::hei())
            .child(self.echo_backdrop(lk, backdrop))
            .child(div().relative().px(px(pad)).pt(px(if wide { 30. } else { 22. })).pb(px(if wide { 26. } else { 20. })).child(body));
        div()
            .w_full()
            .max_w(px(twilight_ui::nova::column(MAX_W)))
            .mx_auto()
            .px(px(side))
            .pt(px(twilight_ui::nova::space(if wide { 24. } else { 16. })))
            .child(card)
            .into_any_element()
    }

    /// What lies on the card behind its words and portrait: the light behind the portrait, the
    /// screen beyond its rings and the ripples, all kept inside the rounded corners.
    fn echo_backdrop(&self, lk: &Look, bd: Backdrop) -> AnyElement {
        let f = lk.f;
        let dark = !f.light;
        let (glow, glow2) = if f.light {
            (hex(0xffffff).opacity(0.5), f.ink2.opacity(0.14))
        } else {
            (f.ink.opacity(0.24), f.ink2.opacity(0.2))
        };
        let screen_ink = mix(lk.ground.1, f.ink, if f.light { 0.36 } else { 0.3 });
        let text = f.text;
        canvas(
            |_, _, _| (),
            move |bo, _, w, _| {
                let Some(at) = bd.center.get() else { return };
                let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                let card = (bo.size.width.as_f32(), bo.size.height.as_f32());
                let c = (at.0 - o.0, at.1 - o.1);
                let (r0, pitch) = (bd.r0, bd.pitch);
                let lit = expo(bd.grow * 1.4) * (1. + 0.1 * bd.live * (1.8 * bd.clock).sin());
                paint_glow(w, o, (c.0 - r0 * 1.5, c.1 + r0 * 0.9), r0 * 0.8, r0 * 1.9, glow2.opacity(glow2.a * lit));
                paint_glow(w, o, c, r0 * 1.1, r0 * 1.7, glow.opacity(glow.a * lit));
                let rin = r0 + twilight_ui::nova::pitch(pitch) * (RINGS as f32 + 1.4);
                let span = r0 * 1.5;
                paint_halo(w, o, card, c, rin, span, twilight_ui::nova::pitch((pitch * 0.8).max(7.5)), &bd, dark, screen_ink);
                paint_echoes(w, o, card, c, rin + span * 0.55, expo(bd.grow), (bd.spin * 0.14).fract(), text);
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn echo_back(&self, lk: &Look, mo: &Mo, b: &Beat, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lk.f;
        let (st, hv) = hover("ape-hv-back", mo, w, cx);
        let el = press("artist-back-link", true, emit(&self.signal, Signal::Back), w, cx)
            .role(Role::Button)
            .aria_label("返回艺术家列表")
            .on_hover(track_hover(&st))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded_full()
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .child(
                div()
                    .size(px(34.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(mix(f.plate, f.pill, hv))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(posed(side_chevron(mix(f.text, f.on_pill, hv), 14., false, 1.6), 1., -2. * hv, 0.)),
            )
            .child(hei(13.5, FontWeight::MEDIUM).whitespace_nowrap().text_color(mix(f.soft, f.text, hv)).child("音乐库 / 艺术家"));
        rise(audit("back", el), b.out(0.05, 0.8), 10.)
    }

    /// The portrait in its round window, the rings around it, and the credit; and what the
    /// card's backdrop needs to carry them outwards.
    #[allow(clippy::too_many_arguments)]
    fn echo_stage(&self, data: &Value, lk: &Look, mo: &Mo, b: &Beat, live: &Live, stage: Stage, w: &mut Window, cx: &mut Context<Self>) -> (AnyElement, Backdrop) {
        let f = lk.f;
        let s = stage.side;
        let r0 = 0.38 * s;
        let pitch = (s / 34.).clamp(9., 13.);
        let c = (s / 2., s / 2.);
        let mut ents = [0f32; RINGS];
        for (i, e) in ents.iter_mut().enumerate() {
            *e = b.lin(0.32 + 0.07 * i as f32, 0.95);
        }
        let arc_k = b.out(0.25, 1.4);
        let dark = !f.light;
        let ink = mix(lk.ground.1, f.ink, if f.light { 0.62 } else { 0.55 });
        let (ink2, text) = (f.ink2, f.text);
        let (spin, live_k, clock) = (live.spin, live.k, mo.loop_clock());
        let screens = stage.screens;
        let seed = stage.seed;
        let center = Rc::new(Cell::new(None));
        let backdrop = Backdrop {
            center: center.clone(),
            screens: screens.clone(),
            seed,
            r0,
            pitch,
            grow: b.lin(0.55, 1.7),
            spin,
            live: live_k,
            clock,
        };
        let art = canvas(
            move |bo, _, _| center.set(Some((bo.origin.x.as_f32() + c.0, bo.origin.y.as_f32() + c.1))),
            move |bo, _, w, _| {
                let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                paint_rings(w, o, c, r0, pitch, &screens, seed, &ents, spin, live_k, clock, dark, ink, ink2);
                if arc_k > 0.001 {
                    let a0 = -PI / 2.;
                    stroke_line(w, o, &arc_pts(c.0, c.1, r0 + pitch * 0.55, a0, a0 + TAU * arc_k), arc_k >= 0.999, 1.2, text.opacity(0.4));
                }
            },
        )
        .absolute()
        .inset_0();

        let caption = self.face_caption(data);
        let name = data["displayName"].as_str().filter(|s| !s.is_empty()).or(self.artist.as_ref().map(|a| a.name.as_str())).unwrap_or_default();
        let letter = initial(name);
        let has_photo = stage.picture.is_some();
        let window = match stage.picture {
            Some(src) => {
                let letter = letter.clone();
                img(src)
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(move || face(&letter, "人物照片暂不可用", r0, f))
                    .into_any_element()
            }
            None => face(&letter, caption, r0, f),
        };
        let pk = b.out(0.18, 1.1);
        let breathe = 1. + 0.014 * live.k * (2.4 * mo.loop_clock()).sin();
        let circle = div().size_full().rounded_full().overflow_hidden().bg(f.plate).opacity(pk).child(window);
        // One listener records the window, and the photo's box when there is one.
        let portrait = div()
            .on_children_prepainted(move |b, _, cx| {
                if has_photo {
                    twilight_ui::audit::record("artist-photo-box".into(), b.clone(), cx);
                    twilight_ui::audit::record("artist-photo-footprint".into(), b.clone(), cx);
                }
                twilight_ui::audit::record("artist-portrait".into(), b, cx);
            })
            .absolute()
            .left(px(c.0 - r0))
            .top(px(c.1 - r0))
            .size(px(r0 * 2.))
            .child(posed(circle, (0.9 + 0.1 * pk) * breathe, 0., 0.));
        let credit = data["photo"]["attribution"].is_object().then(|| {
            let node = self.echo_credit(&data["photo"]["attribution"], lk, mo, w, cx);
            let d = r0 * std::f32::consts::FRAC_1_SQRT_2;
            div().absolute().left(px(c.0 + d - 17.)).top(px(c.1 + d - 17.)).child(rise(div().child(node), b.out(0.7, 0.8), 6.))
        });
        (div().relative().size(px(s)).flex_shrink_0().child(art).child(portrait).children(credit).into_any_element(), backdrop)
    }

    fn face_caption(&self, data: &Value) -> &'static str {
        if self.busy && self.doc.is_none() {
            "正在读取人物资料…"
        } else if !self.error.is_empty() && self.doc.is_none() {
            "人物资料读取失败"
        } else if data["hiddenImage"] == true {
            "已隐藏人物照片"
        } else if data["photoError"].is_string() || self.doc.as_ref().is_some_and(|d| d.photo.is_some()) {
            "人物照片暂不可用"
        } else {
            "暂无人物照片"
        }
    }

    /// The photo's source and license: a small round button on the window's rim that opens a
    /// card under it.
    fn echo_credit(&self, attr: &Value, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, f, accent, .. } = *lk;
        let open = self.credit_open;
        let this = cx.weak_entity();
        // A press outside closes the card on mouse down; the click on this button that follows
        // must not open it again.
        let shut = w.use_keyed_state("ape-credit-shut", cx, |_, _| None::<Instant>);
        let toggle: Act = {
            let this = this.clone();
            let guard = shut.clone();
            Rc::new(move |_, cx| {
                let recent = guard.read(cx).is_some_and(|t| t.elapsed().as_millis() < 300);
                let _ = this.update(cx, |s, cx| {
                    if recent && !s.credit_open {
                        return;
                    }
                    s.credit_open = !s.credit_open;
                    cx.notify();
                });
            })
        };
        let (st, hv) = hover("ape-hv-credit", mo, w, cx);
        let lit = hv.max(if open { 1. } else { 0. });
        let esc = this.clone();
        let trigger = press("artist-photo-credit", true, toggle, w, cx)
            .role(Role::Button)
            .aria_label("歌手图片来源与许可")
            .aria_expanded(open)
            .on_hover(track_hover(&st))
            .size(px(34.))
            .rounded_full()
            .border_2()
            .border_color(lk.ground.1)
            .bg(mix(f.pill, f.text, 0.3 * lit))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .on_key_down(move |e, _, cx| {
                if e.keystroke.key == "escape" {
                    let _ = esc.update(cx, |s, cx| {
                        if s.credit_open {
                            s.credit_open = false;
                            cx.notify();
                        }
                    });
                }
            })
            .child(figure(14., FontWeight::BOLD).italic().text_color(f.on_pill).child("i"));
        let mut node = div().relative().child(audit("photo-credit", posed(trigger, 1. + 0.08 * hv, 0., 0.)));
        if open {
            let at = *w.use_keyed_state("ape-credit-at", cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let p = cx.global::<ActiveThemeState>().palette.clone();
            let out = this.clone();
            let panel = div()
                .id("ape-credit-panel")
                .occlude()
                .w(px(320.))
                .p(px(16.))
                .rounded(twilight_ui::nova::rad(22.))
                .bg(k.lift)
                .border_1()
                .border_color(k.hair)
                .shadow(vec![BoxShadow {
                    color: hex(0x000000).opacity(if k.dark { 0.42 } else { 0.12 }),
                    offset: point(px(0.), px(18.)),
                    blur_radius: px(44.),
                    spread_radius: px(-10.),
                    inset: false,
                }])
                .font_family(twilight_ui::nova::hei())
                .text_color(k.ink)
                .flex()
                .flex_col()
                .gap(px(10.))
                .on_mouse_down_out(move |_, w, cx| {
                    shut.update(cx, |s, _| *s = Some(Instant::now()));
                    let _ = out.update(cx, |s, cx| {
                        s.credit_open = false;
                        cx.notify();
                    });
                    w.refresh();
                })
                .child(row().gap(px(10.)).child(glyph(1, accent, 12.)).child(hei(14., FontWeight::SEMIBOLD).child("图片来源与许可")))
                .child(
                    div()
                        .id("artist-photo-credit-scroll")
                        .overflow_y_scroll()
                        .max_h(px(180.))
                        .text_size(px(13.))
                        .line_height(px(21.))
                        .text_color(k.mute)
                        .child(credit(attr, "photo", &p)),
                );
            let panel = posed(panel.opacity(mk), 0.94 + 0.06 * mk, 0., -8. * (1. - mk));
            node = node.child(
                div()
                    .absolute()
                    .top(px(42.))
                    .left_0()
                    .child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(5)),
            );
        }
        node.into_any_element()
    }

    /// The name, the figures, what is playing and the actions.
    #[allow(clippy::too_many_arguments)]
    fn echo_words(&self, a: &ArtistContext, data: &Value, lk: &Look, mo: &Mo, b: &Beat, live: &Live, words_w: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let f = lk.f;
        let name = data["displayName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&a.name).to_owned();
        let country = data["country"]["value"].as_str().filter(|s| !s.is_empty());
        let kicker = row()
            .gap(px(10.))
            .child(glyph(3, f.pill, 11.))
            .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).whitespace_nowrap().child(match country {
                Some(c) => format!("艺术家 · {c}"),
                None => "艺术家".to_string(),
            }));

        // The name rises into place from behind a mask.
        let measure = words_w.min(860.);
        let size = headline_size(&name, measure, &[78., 68., 60., 54., 48., 42., 36., 30.]);
        let lh = (size * twilight_ui::nova::leading(1.14)).round();
        let lines = if text_width(&name, size) > measure { 2. } else { 1. };
        let tk = b.out(0.12, 1.1);
        let heading = div()
            .id("local-artist-title")
            .min_w_0()
            .role(Role::Heading)
            .aria_level(2)
            .font_family(twilight_ui::nova::hei())
            .font_weight(twilight_ui::nova::weight(FontWeight::BOLD))
            .text_size(px(size))
            .line_height(px(lh))
            .child(name.clone());
        let title = div().mt(px(14.)).w_full().overflow_hidden().child(posed(audit("title", heading).opacity((tk * 1.6).min(1.)), 1., 0., lh * lines * 1.05 * (1. - tk)));
        let original = (name != a.name).then(|| hei(17., FontWeight::MEDIUM).mt(px(8.)).text_color(f.soft).child(a.name.clone()));

        // Figures count up as the band opens.
        let cnt = b.out(0.45, 1.4);
        let fig = |n: usize, unit: &'static str| {
            div()
                .flex()
                .items_baseline()
                .gap(px(6.))
                .child(figure(twilight_ui::nova::title(30.), FontWeight::SEMIBOLD).text_color(f.text).child(grouped((n as f32 * cnt).round() as u64)))
                .child(hei(13.5, FontWeight::MEDIUM).text_color(f.soft).whitespace_nowrap().child(unit))
        };
        let mut figures = row().flex_wrap().items_end().gap_x(px(28.)).gap_y(px(12.)).child(fig(a.album_count, "张本地专辑")).child(fig(a.track_count, "首歌曲"));
        if live.ours > 0.01 {
            let what = match (live.album.as_deref().filter(|s| !s.is_empty()), live.playing) {
                (Some(album), true) => format!("正在播放 · {album}"),
                (None, true) => "正在播放".to_string(),
                (Some(album), false) => format!("已暂停 · {album}"),
                (None, false) => "已暂停".to_string(),
            };
            figures = figures.child(posed(
                row()
                    .gap(px(10.))
                    .pb(px(5.))
                    .pl(px(20.))
                    .border_l_1()
                    .border_color(f.faint)
                    .max_w(px(340.))
                    .opacity(live.ours)
                    .child(hei(13.5, FontWeight::MEDIUM).min_w_0().truncate().text_color(f.soft).child(what)),
                1.,
                0.,
                6. * (1. - live.ours),
            ));
        }

        let actions = self.echo_actions(a, lk, mo, w, cx);
        let saved = (!data["savedChoice"].is_null() && (data["subject"].is_null() || data["shared"] == true)).then(|| self.echo_saved(lk, mo, w, cx));
        col()
            .w_full()
            .items_start()
            .child(rise(kicker, b.out(0.08, 0.9), 12.))
            .child(title)
            .children(original.map(|o| rise(o, b.out(0.24, 0.9), 12.)))
            .child(rise(figures.mt(px(24.)), b.out(0.32, 0.9), 14.))
            .child(rise(actions.mt(px(26.)), b.out(0.4, 0.9), 16.))
            .children(saved.map(|s| rise(s.mt(px(20.)), b.out(0.48, 0.9), 10.)))
    }

    fn echo_actions(&self, a: &ArtistContext, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let f = lk.f;
        let enabled = a.track_count > 0;

        let (pst, phv) = hover("ape-hv-play", mo, w, cx);
        let phv = if enabled { phv } else { 0. };
        let play = press("artist-play-all", enabled, emit(&self.signal, Signal::Play { shuffle: false }), w, cx)
            .role(Role::Button)
            .aria_label("播放全部")
            .on_hover(track_hover(&pst))
            .h(px(50.))
            .pl(px(9.))
            .pr(px(24.))
            .rounded_full()
            .bg(f.pill)
            .flex()
            .items_center()
            .gap(px(12.))
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .child(posed(
                div().size(px(32.)).rounded_full().bg(f.on_pill).flex().items_center().justify_center().child(posed(play_pause_mark(f.pill, 11., 0.), 1., 1., 0.)),
                1. + 0.1 * phv,
                0.,
                0.,
            ))
            .child(hei(15., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(f.on_pill).child("播放全部"));
        let play = audit("play-all", posed(play, 1. + 0.03 * phv, 0., 0.));

        let (sst, shv) = hover("ape-hv-shuffle", mo, w, cx);
        let shv = if enabled { shv } else { 0. };
        let sfg = mix(f.text, f.on_pill, shv);
        let shuffle = press("artist-shuffle", enabled, emit(&self.signal, Signal::Play { shuffle: true }), w, cx)
            .role(Role::Button)
            .aria_label("随机播放")
            .on_hover(track_hover(&sst))
            .h(px(50.))
            .px(px(20.))
            .rounded_full()
            .bg(mix(f.plate, f.pill, shv))
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .child(posed(twilight_ui::ThemeIcon::new(twilight_theme::ThemeIconSlot::PlaybackShuffle).size(px(17.)).color(sfg), 1., 2. * shv, 0.))
            .child(hei(14.5, FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(sfg).child("随机播放"));
        let shuffle = audit("shuffle", shuffle);

        // Manage: a round button that opens into its label when pointed at, filled while open.
        let this = cx.weak_entity();
        let (mst, mhv) = hover("ape-hv-manage", mo, w, cx);
        let opened = glide("ape-manage-open", if self.manager { 1. } else { 0. }, 0.42, mo, w, cx);
        let ex = mhv.max(opened);
        let span = text_width("管理资料", 13.) + 18.;
        let bg = mix(mix(f.plate, f.pill, mhv), f.pill, opened);
        let fg = mix(mix(f.text, f.on_pill, mhv), f.on_pill, opened);
        let manage = press("artist-manage", true, act(&this, |s, cx| s.toggle_manager(cx)), w, cx)
            .role(Role::Button)
            .aria_label("管理资料")
            .aria_expanded(self.manager)
            .on_hover(track_hover(&mst))
            .h(px(50.))
            .w(px(50. + span * ex))
            .flex_shrink_0()
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .child(div().size(px(50.)).flex_shrink_0().flex().items_center().justify_center().child(prime_icon("sliders-h", px(17.), fg)))
            .child(
                div()
                    .overflow_hidden()
                    .w(px(span * ex))
                    .child(hei(13., FontWeight::SEMIBOLD).line_height(px(18.)).whitespace_nowrap().text_color(fg).opacity(ex).child("管理资料")),
            );
        let manage = audit("manage", manage);
        // Closed, the disclosure is the button; open, it is the manager below the band.
        let manage = if self.manager { manage } else { audit("manage-disclosure", manage) };
        row().flex_wrap().gap(px(10.)).child(play).child(shuffle).child(div().w(px(4.))).child(manage)
    }

    fn echo_saved(&self, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let f = lk.f;
        let this = cx.weak_entity();
        let (st, hv) = hover("ape-hv-choose", mo, w, cx);
        let link = press("artist-choose-auto", !self.saving, act(&this, |s, cx| s.choose(true, cx)), w, cx)
            .role(Role::Button)
            .aria_label("恢复自动选择")
            .on_hover(track_hover(&st))
            .rounded(twilight_ui::nova::rad(4.))
            .focus_visible(move |s| s.shadow(ring(f.text)))
            .child(underlined("恢复自动选择", f.text, f.text, hv));
        row()
            .flex_wrap()
            .gap(px(12.))
            .child(glyph(0, f.pill, 7.))
            .child(hei(13.5, FontWeight::MEDIUM).text_color(f.soft).child("已保存一个人物资料选择。"))
            .child(audit("choose-auto", link))
    }

    /// The sections as a rail of tabs, with a pill that slides between them: its leading edge
    /// sets off first and the trailing edge follows, so it stretches on the way.
    fn echo_tabs(&self, lk: &Look, mo: &Mo, b: &Beat, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lk.f;
        let Some(a) = self.artist.as_ref() else { return div().into_any_element() };
        let active = self.sections.tab.index();
        let focuses: Vec<FocusHandle> = (0..5)
            .map(|i| {
                w.use_keyed_state(SharedString::from(format!("artist-profile-tab-focus-{i}")), cx, |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(i == active)
            })
            .collect();
        let spots = w.use_keyed_state("ape-tab-spots", cx, |_, _| Rc::new(Cell::new([(0f32, 0f32, 0f32); 5]))).read(cx).clone();
        let dir = w.use_keyed_state("ape-tab-last", cx, move |_, _| (active, true)).update(cx, |s, _| {
            if s.0 != active {
                s.1 = active > s.0;
                s.0 = active;
            }
            s.1
        });
        let all = spots.get();
        let spot = all[active];
        let measured = spot.2 > 0.;
        let (lead, trail) = (0.34, 0.56);
        let (x0, x1) = if measured {
            (
                glide("ape-tab-l", spot.0, if dir { trail } else { lead }, mo, w, cx),
                glide("ape-tab-r", spot.0 + spot.2, if dir { lead } else { trail }, mo, w, cx),
            )
        } else {
            (0., 0.)
        };

        let cell = spots.clone();
        let mut track = div()
            .on_children_prepainted(move |bs, w, _| {
                if bs.len() < 7 {
                    return;
                }
                let o = bs[0].origin;
                let old = cell.get();
                let mut next = old;
                for (i, n) in next.iter_mut().enumerate() {
                    let t = &bs[i + 2];
                    *n = ((t.origin.x - o.x).as_f32(), (t.origin.y - o.y).as_f32(), t.size.width.as_f32());
                }
                if next.iter().zip(old.iter()).any(|(p, q)| (p.0 - q.0).abs() > 0.5 || (p.1 - q.1).abs() > 0.5 || (p.2 - q.2).abs() > 0.5) {
                    cell.set(next);
                    w.refresh();
                }
            })
            .id("artist-section-tabs")
            .role(Role::TabList)
            .aria_label("艺术家详情分区")
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .p(px(5.))
            .gap(px(2.))
            .rounded_full()
            .bg(f.plate)
            .child(div().absolute().left_0().top_0().w(px(0.)).h(px(0.)))
            .child(div().absolute().left(px(x0)).top(px(spot.1)).w(px((x1 - x0).max(0.))).h(px(40.)).rounded_full().bg(f.pill));
        for (i, title) in TITLES.iter().enumerate() {
            let on = i == active;
            let (st, hv) = hover(SharedString::from(format!("ape-hv-tab-{i}")), mo, w, cx);
            let (l, _, wd) = all[i];
            let lit = if measured && wd > 0. {
                ((x1.min(l + wd) - x0.max(l)) / wd).clamp(0., 1.)
            } else if on {
                1.
            } else {
                0.
            };
            let fg = mix(mix(f.soft, f.text, hv), f.on_pill, lit);
            let count = match i {
                1 => Some(a.album_count),
                2 => Some(a.track_count),
                _ => None,
            };
            let signal = self.signal.clone();
            let keyboard = self.signal.clone();
            let targets = focuses.clone();
            let focus = focuses[i].clone();
            let observed = focus.clone();
            let tab = div()
                .id(SharedString::from(format!("artist-profile-tab-{i}")))
                .track_focus(&focus)
                .role(Role::Tab)
                .aria_label(*title)
                .aria_selected(on)
                .on_hover(track_hover(&st))
                .cursor_pointer()
                .h(px(40.))
                .px(px(20.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .when(!measured && on, |d| d.bg(f.pill))
                .focus_visible(move |s| s.shadow(ring(f.text)))
                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(fg).child(*title))
                .children(count.map(|n| figure(12.5, FontWeight::MEDIUM).text_color(fg.opacity(0.72)).child(grouped(n as u64))))
                .on_click(move |_, _, _| signal(tab_signal(i)))
                .on_key_down(move |event, window, cx| {
                    let Some(next) = super::super::sections::tab_destination(i, &event.keystroke.key) else { return };
                    targets[next].focus(window, cx);
                    keyboard(tab_signal(next));
                    window.prevent_default();
                    cx.stop_propagation();
                });
            track = track.child(
                div()
                    .on_children_prepainted(move |bounds, w, cx| {
                        twilight_ui::audit::record(format!("artist-tab-{i}"), bounds.clone(), cx);
                        if observed.is_focused(w) {
                            twilight_ui::audit::record(format!("artist-tab-focused-{i}"), bounds, cx);
                        }
                    })
                    .child(tab),
            );
        }
        let rail = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("artist-navigation-row".into(), b, cx))
            .w_full()
            .child(div().id("artist-tab-rail").w_full().overflow_x_scroll().child(div().flex().child(track)));
        rise(rail, b.out(0.5, 0.9), 12.)
    }

    // -----------------------------------------------------------------------------------------
    // Below the band
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn echo_below(&self, a: &ArtistContext, data: &Value, lk: &Look, mo: &Mo, live: &Live, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Look { k, side, .. } = *lk;
        let tab = self.sections.tab;
        let tb = mo.beat(Some(since("ape-tab", &format!("{}|{tab:?}", a.id), w, cx).min(mo.enter - 0.45)));
        let mut parts: Vec<AnyElement> = Vec::new();
        if self.manager {
            parts.push(self.echo_manager(data, lk, mo, w, cx));
        }
        if !self.error.is_empty() {
            parts.push(self.echo_error(lk, mo, w, cx));
        }
        match tab {
            Tab::Songs | Tab::Identity => {}
            Tab::Participation => parts.push(rise(self.echo_participation(lk), tb.out(0.05, 0.9), 18.)),
            Tab::Overview | Tab::Albums => parts.push(self.echo_panel(a, data, lk, mo, &tb, live, w, cx)),
        }
        if parts.is_empty() {
            return None;
        }
        Some(div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).mx_auto().px(px(side)).text_color(k.ink).font_family(twilight_ui::nova::hei()).flex().flex_col().children(parts).into_any_element())
    }

    fn echo_manager(&self, data: &Value, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, accent, .. } = *lk;
        let at = *w.use_keyed_state("ape-manager-at", cx, |_, _| Instant::now()).read(cx);
        let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let manager = css::node(
            self.manager_view(data, &p, cx, w).id("artist-manager").role(Role::Group).aria_label("管理艺术家资料"),
            twilight_theme::native_style::Element::new("section", &["artist-manager"]).attribute(css::MANAGER, "").attribute(css::DETAIL, ""),
        )
        .observe_bounds(|b, _, cx| twilight_ui::audit::record("artist-manager".into(), vec![b], cx));
        let body = div()
            .pt(px(twilight_ui::nova::space(48.)))
            .pb(px(8.))
            .border_b_1()
            .border_color(k.hair)
            .flex()
            .flex_col()
            .child(row().gap(px(12.)).child(glyph(1, accent, 14.)).child(hei(twilight_ui::nova::title(22.), FontWeight::BOLD).text_color(k.ink).child("管理资料")))
            .child(hei(14., FontWeight::NORMAL).mt(px(10.)).max_w(px(720.)).text_color(k.mute).child(SCOPE_NOTE))
            .child(manager);
        audit("manage-disclosure", rise(body, mb.out(0., 0.7), 14.)).into_any_element()
    }

    fn echo_error(&self, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, accent, .. } = *lk;
        let this = cx.weak_entity();
        let (st, hv) = hover("ape-hv-retry", mo, w, cx);
        let retry = press("artist-retry", !self.busy, act(&this, |s, cx| s.load(true, cx)), w, cx)
            .role(Role::Button)
            .aria_label("重试")
            .on_hover(track_hover(&st))
            .rounded(twilight_ui::nova::rad(4.))
            .focus_visible(move |s| s.shadow(ring(accent)))
            .child(underlined("重试", k.ink, accent, hv));
        row()
            .flex_wrap()
            .pt(px(twilight_ui::nova::space(32.)))
            .gap(px(14.))
            .child(glyph(2, accent, 12.))
            .child(hei(14., FontWeight::MEDIUM).text_color(k.ink).child(format!("人物资料读取失败：{}", self.error)))
            .child(audit("retry", retry))
            .into_any_element()
    }

    fn echo_participation(&self, lk: &Look) -> Div {
        let k = lk.k;
        let inner = if let Some((_, panel)) = &self.participation {
            div().child(panel.clone()).into_any_element()
        } else {
            col()
                .gap(px(10.))
                .child(row().gap(px(12.)).child(glyph(3, lk.accent, 12.)).child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).text_color(k.ink).child("参与作品")))
                .child(hei(15., FontWeight::NORMAL).text_color(k.mute).child(if self.busy { "正在读取人物身份…" } else { "确认人物身份后，可浏览已有的参与作品资料。" }))
                .into_any_element()
        };
        div().pt(px(twilight_ui::nova::space(56.))).child(css::surface(div().id("artist-panel-participation").role(Role::TabPanel).child(inner), "section", &["artist-participation"]))
    }

    #[allow(clippy::too_many_arguments)]
    fn echo_panel(&self, a: &ArtistContext, data: &Value, lk: &Look, mo: &Mo, tb: &Beat, live: &Live, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let overview = self.sections.tab == Tab::Overview;
        let panel_id = if overview { "artist-panel-overview" } else { "artist-panel-albums" };
        let mut panel = div().id(panel_id).role(Role::TabPanel).flex().flex_col().pt(px(twilight_ui::nova::space(56.)));
        if overview {
            panel = panel.child(rise(self.echo_biography(a, data, lk, mo, w, cx), tb.out(0.05, 0.9), 18.));
        }
        panel.child(div().mt(px(twilight_ui::nova::space(if overview { 96. } else { 0. }))).child(self.echo_albums(a, lk, mo, live, w, cx))).into_any_element()
    }

    /// The biography: its first sentence set large, the rest folding open, and the
    /// collection's facts beside it.
    fn echo_biography(&self, a: &ArtistContext, data: &Value, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Look { k, accent, cw, .. } = *lk;
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let intro = &data["introduction"];
        let text = intro["value"].as_str().unwrap_or_else(|| {
            if self.busy {
                "正在读取人物资料…"
            } else if data["hiddenIntroduction"] == true {
                "已隐藏介绍"
            } else if data["targetId"].is_string() {
                "暂无可用的艺术家简介。"
            } else if self.doc.is_some() {
                "尚未确认人物身份，可在人物身份中核对，或在管理资料中填写介绍。"
            } else {
                "暂无已保存的人物资料，可在管理资料中查看可用操作。"
            }
        });
        let long = !intro.is_null() && text.encode_utf16().count() > 280;
        let body = pre_line(text);
        let inner = if intro.is_null() {
            div().flex_shrink_0().child(hei(16., FontWeight::NORMAL).line_height(px(28.)).text_color(k.mute).child(body))
        } else {
            let (lead, rest) = split_lead(&body);
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(14.))
                .when(!lead.is_empty(), |d| d.child(hei(19., FontWeight::MEDIUM).line_height(px(34.)).text_color(k.ink).child(lead)))
                .when(!rest.is_empty(), |d| d.child(hei(15.5, FontWeight::NORMAL).line_height(px(29.)).text_color(k.soft).child(rest)))
        };

        // Long biographies fold at a few lines and open smoothly to their measured height.
        let full = w.use_keyed_state("ape-bio-h", cx, |_, _| Rc::new(Cell::new(0f32))).read(cx).clone();
        let open = glide("ape-expand", if self.expanded { 1. } else { 0. }, 0.62, mo, w, cx);
        let clip = 230.;
        let fh = full.get();
        let height = if fh > clip { clip + (fh - clip) * open } else if fh > 0. { fh } else { clip };
        let cell = full.clone();
        let page = k.page;
        let text_box = div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_children_prepainted(move |b, w, _| {
                if let Some(first) = b.first() {
                    let v = first.size.height.as_f32();
                    if (v - cell.get()).abs() > 0.5 {
                        cell.set(v);
                        w.refresh();
                    }
                }
            })
            .when(long, |d| d.h(px(height)))
            .child(inner)
            .when(long && fh > clip && open < 0.999, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(84.))
                        .opacity(1. - open)
                        .bg(linear_gradient(180., linear_color_stop(page.opacity(0.), 0.), linear_color_stop(page, 1.))),
                )
            });
        let expand = long.then(|| {
            let this = cx.weak_entity();
            let (st, hv) = hover("ape-hv-expand", mo, w, cx);
            let words = if self.expanded { "收起简介" } else { "展开全文" };
            let el = press("artist-expand-intro", true, act(&this, |s, cx| {
                s.expanded = !s.expanded;
                cx.notify();
            }), w, cx)
                .role(Role::Button)
                .aria_label(words)
                .aria_expanded(self.expanded)
                .on_hover(track_hover(&st))
                .rounded(twilight_ui::nova::rad(4.))
                .flex()
                .items_center()
                .gap(px(8.))
                .focus_visible(move |s| s.shadow(ring(accent)))
                .child(underlined(words, k.ink, accent, hv))
                .child(chevron_mark(accent, 14., open, 1.6));
            audit("expand-intro", el).mt(px(18.)).flex()
        });
        let attribution = (!intro.is_null()).then(|| {
            let source = if intro["attribution"].is_object() {
                credit(&intro["attribution"], "intro", &p).into_any_element()
            } else {
                div().child(if intro["origin"] == "manual" { "手工介绍" } else { "历史导入资料" }).into_any_element()
            };
            let language = if intro["language"] == "und" { "原文" } else { val(intro, "language") };
            row().flex_wrap().mt(px(24.)).text_size(px(12.5)).line_height(px(20.)).text_color(k.mute).child(source).child(div().child(format!(" · {language}")))
        });
        let bio = col()
            .flex_1()
            .min_w_0()
            .max_w(px(760.))
            .child(row().gap(px(12.)).child(glyph(2, accent, 13.)).child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).text_color(k.ink).child("音乐背后的人")))
            .child(audit("biography", text_box).mt(px(26.)))
            .children(expand)
            .children(attribution);

        let number = |n: usize| figure(twilight_ui::nova::title(26.), FontWeight::SEMIBOLD).text_color(k.ink).child(grouped(n as u64));
        let mut facts = col().w_full().child(fact("本地专辑", number(a.album_count), &k)).child(fact("歌曲", number(a.track_count), &k));
        if let Some(country) = data["country"]["value"].as_str() {
            facts = facts.child(fact("地区", hei(16., FontWeight::SEMIBOLD).text_color(k.ink).child(country.to_owned()), &k));
        }
        let aside = col()
            .flex_shrink_0()
            .child(row().gap(px(10.)).pb(px(12.)).border_b_1().border_color(k.hair).child(glyph(0, accent, 8.)).child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child("你的收藏")))
            .child(facts)
            .when(data["country"]["attribution"].is_object(), |d| {
                d.child(div().mt(px(12.)).text_size(px(12.)).line_height(px(19.)).text_color(k.mute).child(credit(&data["country"]["attribution"], "country", &p)))
            });
        let grid = if cw >= 900. {
            row().items_start().gap(px(72.)).child(bio).child(aside.w(px(260.)))
        } else {
            col().child(bio).child(aside.w_full().mt(px(44.)))
        };
        audit("biography-grid", grid)
    }

    /// The albums: sleeves with their records peeking out, sliding further on hover; the
    /// album playing has its record out and turning.
    fn echo_albums(&self, a: &ArtistContext, lk: &Look, mo: &Mo, live: &Live, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, accent, on_accent, cw, .. } = *lk;
        let data = &self.sections.page;
        let offset = data["offset"].as_u64().unwrap_or(0) as usize;
        let total = data["total"].as_u64().unwrap_or(0) as usize;
        let overview = self.sections.tab == Tab::Overview;
        let mark = format!("{}|{:?}|{offset}|{}", a.id, self.sections.tab, data.is_null());
        let gb = mo.beat(Some(since("ape-grid", &mark, w, cx).min(mo.enter - if overview { 0.6 } else { 0.45 })));
        let this = cx.weak_entity();

        let mut heading = row()
            .justify_between()
            .flex_wrap()
            .gap(px(16.))
            .child(
                row()
                    .gap(px(12.))
                    .child(glyph(3, accent, 12.))
                    .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).text_color(k.ink).child("本地专辑"))
                    .when(!data.is_null(), |d| d.child(figure(16., FontWeight::SEMIBOLD).text_color(accent).child(grouped(total as u64)))),
            );
        if overview && total > 6 {
            let (st, hv) = hover("ape-hv-all", mo, w, cx);
            heading = heading.child(
                press("artist-all-albums", true, emit(&self.signal, Signal::Albums), w, cx)
                    .role(Role::Button)
                    .aria_label("查看全部专辑")
                    .on_hover(track_hover(&st))
                    .rounded(twilight_ui::nova::rad(4.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .focus_visible(move |s| s.shadow(ring(accent)))
                    .child(underlined("查看全部", k.ink, accent, hv))
                    .child(posed(arrow(accent, 1.4).w(px(16.)).h(px(10.)).flex_shrink_0(), 1., 4. * hv, 0.)),
            );
        }

        let cols = (((cw + 28.) / (twilight_ui::nova::tile(180.) + 28.)).floor() as usize).clamp(2, 6);
        let cols = if overview {
            if cols >= 6 {
                6
            } else if cols >= 3 {
                3
            } else {
                2
            }
        } else {
            cols
        };
        let gap = 28.;
        let tile = ((cw - (cols - 1) as f32 * gap) / cols as f32).max(80.);
        let jk = tile / 1.22;

        let body: AnyElement = if !self.sections.error.is_empty() {
            let (st, hv) = hover("ape-hv-shelf-retry", mo, w, cx);
            let retry = press("artist-shelf-retry", !self.sections.loading, act(&this, move |s, cx| s.shelf(offset, cx)), w, cx)
                .role(Role::Button)
                .aria_label("重试")
                .on_hover(track_hover(&st))
                .rounded(twilight_ui::nova::rad(4.))
                .focus_visible(move |s| s.shadow(ring(accent)))
                .child(underlined("重试", k.ink, accent, hv));
            div()
                .id("artist-album-error")
                .role(Role::Alert)
                .mt(px(28.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(14.))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.ink).child(format!("专辑读取失败：{}", self.sections.error)))
                .child(audit("shelf-retry", retry))
                .into_any_element()
        } else if self.sections.loading && data.is_null() {
            let pulse = if mo.on {
                mo.want.set(true);
                0.5 + 0.5 * (mo.clock * 3.).sin()
            } else {
                0.5
            };
            let n = if overview { cols } else { cols * 2 };
            let mut grid = div().grid().grid_cols(cols as u16).gap_x(px(gap)).gap_y(px(44.)).w_full();
            for _ in 0..n {
                grid = grid.child(
                    col()
                        .w(px(tile))
                        .child(div().size(px(jk)).rounded(px((jk * 0.065).min(12.))).bg(mix(k.page, k.ink, 0.04 + 0.03 * pulse)))
                        .child(div().mt(px(16.)).h(px(12.)).w(px(jk * 0.7)).rounded_full().bg(mix(k.page, k.ink, 0.05 + 0.02 * pulse))),
                );
            }
            col()
                .mt(px(32.))
                .gap(px(20.))
                .child(div().id("artist-album-loading").role(Role::Status).child(hei(13.5, FontWeight::MEDIUM).text_color(k.mute).child("正在读取本地专辑…")))
                .child(grid)
                .into_any_element()
        } else if total == 0 {
            hei(15., FontWeight::NORMAL).mt(px(28.)).text_color(k.mute).child("音乐库中暂无这位艺术家的专辑。").into_any_element()
        } else {
            let rows = data["items"].as_array().map(Vec::as_slice).unwrap_or_default();
            let covers = self.album_covers(w, cx);
            let label = (accent, mix(accent, hex(0x111114), 0.45));
            let mut grid = div().grid().grid_cols(cols as u16).items_start().gap_x(px(gap)).gap_y(px(44.)).w_full().mt(px(32.));
            for (i, item) in rows.iter().take(if overview { 6 } else { 12 }).enumerate() {
                let id = val(item, "id").to_owned();
                let title = val(item, "title").to_owned();
                let artist = val(item, "artist").to_owned();
                let year = item["releaseDate"].as_str().and_then(|d| d.get(..4)).filter(|y| y.chars().all(|c| c.is_ascii_digit())).map(str::to_owned);
                let cover = covers.get(i).cloned().flatten();
                let now = live.album.as_deref().is_some_and(|al| !al.is_empty() && al == title);
                let (st, hv) = hover(SharedString::from(format!("ape-hv-album-{i}")), mo, w, cx);
                let now_k = glide(SharedString::from(format!("ape-album-now-{i}")), if now { 1. } else { 0. }, 0.9, mo, w, cx);
                let out = 0.1 + 0.14 * hv.max(now_k);
                let angle = 1.3 * i as f32 + if now { live.spin * 1.6 } else { 0. };
                let disc_c = (jk / 2. + out * jk, jk / 2.);
                let disc_r = 0.46 * jk;
                let disc = canvas(
                    |_, _, _| (),
                    move |bo, _, w, _| {
                        let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                        paint_disc(w, o, disc_c, disc_r, angle, label);
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .w(px(tile))
                .h(px(jk));
                let sleeve = div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size(px(jk))
                    .rounded(px((jk * 0.065).min(12.)))
                    .shadow(vec![BoxShadow {
                        color: hex(0x000000).opacity(if k.dark { 0.42 } else { 0.16 } * (0.6 + 0.4 * hv)),
                        offset: point(px(0.), px(10. + 8. * hv)),
                        blur_radius: px(24. + 10. * hv),
                        spread_radius: px(-8.),
                        inset: false,
                    }])
                    .child(jacket(&title, cover.as_deref(), jk, k.dark));
                let art = div().relative().w(px(tile)).h(px(jk)).child(disc).child(posed(sleeve, 1., 0., -5. * hv));
                let meta = [year, (!artist.is_empty() && artist != a.name).then(|| artist.clone())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let words = col()
                    .mt(px(16.))
                    .w(px(jk))
                    .gap(px(4.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(hei(15., FontWeight::SEMIBOLD).line_height(px(21.)).min_w_0().truncate().text_color(mix(k.ink, accent, hv.max(now_k))).child(title.clone())),
                    )
                    .when(!meta.is_empty(), |d| d.child(hei(13., FontWeight::NORMAL).min_w_0().truncate().text_color(k.mute).child(meta)));
                let card = press(format!("artist-release-{id}"), true, emit(&self.signal, Signal::OpenAlbum(id.clone())), w, cx)
                    .role(Role::Button)
                    .aria_label(format!("打开专辑 {title}，{artist}"))
                    .on_hover(track_hover(&st))
                    .w(px(tile))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .rounded(twilight_ui::nova::rad(8.))
                    .focus_visible(move |s| s.shadow(ring(accent)))
                    .child(art)
                    .child(words);
                grid = grid.child(rise(audit(&format!("album-{i}"), card).min_w_0(), gb.out(0.08 + 0.05 * i as f32, 0.9), 22.));
            }
            audit("album-grid", grid).into_any_element()
        };

        let pages = (!overview && total > 12).then(|| {
            let mut nav = div().id("artist-album-pagination").aria_label("艺术家专辑分页").mt(px(44.)).flex().items_center().justify_end().gap(px(14.));
            for (id, title, target, enabled, right) in [
                ("shelf-prev", "上一页专辑", offset.saturating_sub(12), offset > 0, false),
                ("shelf-next", "下一页专辑", offset + 12, offset + 12 < total, true),
            ] {
                if right {
                    nav = nav.child(figure(14., FontWeight::MEDIUM).text_color(k.mute).child(format!("{} / {}", offset / 12 + 1, total.div_ceil(12))));
                }
                let en = enabled && !self.sections.loading;
                let (st, hv) = hover(SharedString::from(format!("ape-hv-{id}")), mo, w, cx);
                let hv = if en { hv } else { 0. };
                let el = press(format!("artist-{id}"), en, act(&this, move |s, cx| s.shelf(target, cx)), w, cx)
                    .role(Role::Button)
                    .aria_label(title)
                    .on_hover(track_hover(&st))
                    .size(px(44.))
                    .rounded_full()
                    .bg(mix(k.field, accent, hv))
                    .flex()
                    .items_center()
                    .justify_center()
                    .focus_visible(move |s| s.shadow(ring(accent)))
                    .child(posed(side_chevron(mix(k.ink, on_accent, hv), 16., right, 1.6), 1., if right { 2. } else { -2. } * hv, 0.));
                nav = nav.child(audit(id, el));
            }
            nav
        });
        col().w_full().child(rise(heading, gb.out(0., 0.8), 14.)).child(body).children(pages).into_any_element()
    }
}
