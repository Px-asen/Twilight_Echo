//! Echo library home: the default preset's "我的音乐库", in the language of the Echo homes and
//! song lists.
//!
//! The page opens on a stage in the colour of the liked-songs cover. The listener's portrait,
//! name and figures sit on the left; on the right the liked cover is a record sleeve with its
//! record half drawn out, turning while music plays. Along the bottom of the stage the library
//! stands as a skyline, one bar per stretch of playlists, its height their length; the bars
//! under the pointer rise like keys pressed from below. Below the stage sit the two listening
//! shortcuts as bold flat tiles, the playlists as covers on plates of their own colour, the
//! saved albums and artists, the sync switch and the page's mark.
//!
//! Every control of the original page is kept with its id, action and keyboard gesture: the
//! source menu, downloads, liked list and play, heart mode, follows and fans, the playlist tabs,
//! drag and drop and Alt + ↑ / ↓ ordering, the context menu and more button, saved shelves and
//! release filters, and the listening sync. Every word is a real label in the UI language.
//!
//! Motion is derived from time during render and frames are only requested while something
//! moves: the entrance, a section scrolling into view, a hover, the colour crossfade or the
//! record while music plays.

use super::super::echo_detail::{Kit, MAX_W, RADIUS, ctl, rrect, string, visual_frame, waudit};
use super::super::ncm_management::Request;
use super::super::view::{DraggedPlaylist, accepts, audit, label};
use super::view::{class_label, classify};
use super::*;
use gpui::{
    Anchor, AnyElement, App, Bounds, BoxShadow, ClickEvent, FontWeight, Hsla, MouseButton, ObjectFit, Pixels, Role,
    SharedString, Toggled, Window, anchored, canvas, deferred, div, img, point, relative,
};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Instant;
use twilight_core::ArtworkSize;
use twilight_pages::local_pages::echo_kit::*;
use twilight_ui::icons::prime_icon;

const COVER_KEYS: [&str; 3] = ["coverSource", "cover", "coverUrl"];
const SAVED_KEYS: [&str; 5] = ["coverSource", "cover", "picUrlSource", "picUrlSmall", "picUrl"];
/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.8;
const GAP: f32 = 24.;
/// The skyline band along the bottom of the stage.
const BAND: f32 = 54.;
const BAND_NARROW: f32 = 38.;

type Act = Box<dyn Fn(&mut Library, &mut Window, &mut Context<Library>)>;

/// State kept while the page is shown. It lives in keyed element state, so it is dropped when
/// the page is left and the entrance plays again on return.
struct HomeState {
    born: Instant,
    enter: Instant,
    key: String,
    tone: Option<ToneFade>,
    host: Rc<Cell<f32>>,
    shut: Option<Instant>,
}

/// Everything one render pass of the page shares.
#[derive(Clone)]
struct Lx {
    k: Kit,
    tn: Tone,
    f: Field,
    hues: [[f32; 3]; 3],
    mo: Mo,
    side: f32,
    cw: f32,
    playing: bool,
}

impl Lx {
    fn wash(&self) -> Hsla {
        mix(self.k.page, self.tn.accent, if self.k.dark { 0.18 } else { 0.11 })
    }
    fn beat(&self) -> Beat {
        self.mo.beat(Some(self.mo.enter))
    }
}

/// How a pill reads: on the stage's colour field or on the page.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    FieldSolid,
    FieldGhost,
    Accent,
    Soft,
}

/// The mark a pill leads with.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    Play,
    Heart,
    Download,
    Plus,
    Cloud,
}

/// When a section first came into view, so sections below the fold enter as they are reached.
fn seen(key: &str, mo: &Mo, w: &mut Window, cx: &mut App) -> (Beat, AnyElement) {
    let state = w.use_keyed_state(SharedString::from(key.to_owned()), cx, |_, _| Seen { span: Rc::new(Cell::new(None)), at: None });
    let (span, at) = {
        let s = state.read(cx);
        (s.span.clone(), s.at)
    };
    let t = match at {
        Some(at) => Some(at.elapsed().as_secs_f32()),
        None => match span.get() {
            Some((top, bottom)) if top < mo.vh - 60. && bottom > 0. => {
                state.update(cx, |s, _| s.at = Some(Instant::now()));
                mo.want.set(true);
                Some(0.)
            }
            Some(_) => None,
            None => {
                if mo.on {
                    mo.want.set(true);
                }
                None
            }
        },
    };
    if at.is_some() {
        return (mo.beat(t), div().size_0().into_any_element());
    }
    let wake = mo.on && t.is_none();
    let vh = mo.vh;
    let probe = canvas(
        move |b, w, _| {
            let (top, bottom) = (b.origin.y.as_f32(), (b.origin.y + b.size.height).as_f32());
            span.set(Some((top, bottom)));
            if wake && w.is_window_active() && top < vh - 60. && bottom > 0. {
                w.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element();
    (mo.beat(t), probe)
}

/// Computes the visible `[first_row, last_row)` slice for a uniform card grid
/// given the grid's viewport-relative top Y coordinate, viewport height, total
/// row count, and vertical row stride.
fn grid_visible_rows(grid_top: Option<f32>, vh: f32, total_rows: usize, row_stride: f32) -> (usize, usize) {
    if total_rows == 0 || row_stride <= 0. {
        return (0, 0);
    }
    let Some(top) = grid_top else {
        return (0, total_rows.min(3));
    };
    let overscan = (row_stride * 0.5).max(140.);
    let first = (((-overscan - top) / row_stride).floor() as isize).clamp(0, total_rows as isize) as usize;
    let last = ((((vh + overscan) - top) / row_stride).ceil() as isize).clamp(0, total_rows as isize) as usize;
    (first, last.max(first))
}

/// A stable pseudo-random value in 0..1.
fn noise(seed: &str, i: usize) -> f32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in seed.bytes().chain(i.to_le_bytes()) {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// A smooth curve through `levels`, sampled at `u` in 0..1.
fn curve(levels: &[f32], u: f32) -> f32 {
    let n = levels.len();
    match n {
        0 => return 0.,
        1 => return levels[0],
        _ => {}
    }
    let x = u.clamp(0., 1.) * (n - 1) as f32;
    let i = (x.floor() as usize).min(n - 2);
    let t = x - i as f32;
    let at = |k: isize| levels[(i as isize + k).clamp(0, n as isize - 1) as usize];
    let (p0, p1, p2, p3) = (at(-1), at(0), at(1), at(2));
    0.5 * (2. * p1 + (-p0 + p2) * t + (2. * p0 - 5. * p1 + 4. * p2 - p3) * t * t + (-p0 + 3. * p1 - 3. * p2 + p3) * t * t * t)
}

/// The library as a landscape: one level per playlist, from its length.
fn skyline(playlists: &[Value], seed: &str) -> Vec<f32> {
    let counts: Vec<f32> = playlists.iter().map(|v| v["trackCount"].as_f64().unwrap_or(0.).max(0.) as f32).collect();
    if counts.len() < 3 {
        return (0..12).map(|i| 0.3 + 0.45 * noise(seed, i)).collect();
    }
    let logs: Vec<f32> = counts.iter().map(|c| (1. + c).ln()).collect();
    let (lo, hi) = logs.iter().fold((f32::MAX, 0_f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = (hi - lo).max(0.6);
    logs.iter().map(|v| 0.22 + 0.78 * (v - lo) / span).collect()
}

/// What the stage canvas paints: the record behind the sleeve and the skyline.
#[derive(Clone, Copy)]
struct StagePaint {
    record: bool,
    cover_x: f32,
    cover_y: f32,
    s: f32,
    slide: f32,
    spin: f32,
    disc: Hsla,
    groove: Hsla,
    sheen: Hsla,
    label: Hsla,
    label_mark: Hsla,
    band: f32,
    bar: Hsla,
    bar_hot: Hsla,
    grow_t: f32,
    pulse: f32,
    clock: f32,
}

fn paint_home_stage(w: &mut Window, b: Bounds<Pixels>, sp: &StagePaint, levels: &[f32]) {
    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());

    // The record, drawn out of its sleeve to the right.
    if sp.record && sp.slide > 0.001 {
        let r = sp.s * 0.47;
        let c = (sp.cover_x + sp.s / 2. + sp.s * 0.44 * sp.slide, sp.cover_y + sp.s / 2.);
        dot(w, o, c, r, sp.disc);
        for g in [0.94, 0.86, 0.78, 0.69, 0.6, 0.52] {
            stroke_ring(w, o, c, r * g, 1., sp.groove);
        }
        for k in 0..2 {
            let a0 = sp.spin + k as f32 * PI;
            stroke_line(w, o, &arc_pts(c.0, c.1, r * 0.74, a0, a0 + 0.62), false, r * 0.3, sp.sheen);
        }
        dot(w, o, c, r * 0.3, sp.label);
        let m = (c.0 + r * 0.19 * sp.spin.cos(), c.1 + r * 0.19 * sp.spin.sin());
        dot(w, o, m, r * 0.045, sp.label_mark);
        dot(w, o, c, r * 0.035, sp.disc);
    }

    // The skyline: bars on a baseline, rising under the pointer.
    if levels.is_empty() || sp.band <= 0. || !twilight_ui::nova::halftone() {
        return;
    }
    let mouse = w.mouse_position();
    let (mx, my) = (mouse.x.as_f32() - o.0, mouse.y.as_f32() - o.1);
    let inside = mx >= 0. && mx <= bw && my >= 0. && my <= bh;
    let pitch = twilight_ui::nova::pitch(9.);
    let inset = RADIUS + 6.;
    let span = (bw - 2. * inset).max(1.);
    let n = ((span / pitch).floor() as usize).max(2);
    let base = bh - 20.;
    let bar_w = twilight_ui::nova::dot(3.5);
    for j in 0..n {
        let x = inset + span * j as f32 / (n - 1) as f32;
        let u = j as f32 / (n - 1) as f32;
        let grow = expo(((sp.grow_t - 0.3 - u * 0.6) / 0.8).clamp(0., 1.));
        if grow <= 0.001 {
            continue;
        }
        let beat = if sp.pulse > 0.001 {
            1. + sp.pulse * 0.16 * (sp.clock * 4.2 - j as f32 * 0.55).sin() * (0.5 + 0.5 * (sp.clock * 1.3 + j as f32 * 0.21).sin())
        } else {
            1.
        };
        let near = if inside { (1. - ((mx - x).abs() / 70.).min(1.)).powi(2) } else { 0. };
        let level = (curve(levels, u) * beat).clamp(0.08, 1.15);
        let h = (sp.band * (level * (0.82 + 0.18 * near) + 0.28 * near)).max(bar_w) * grow;
        let top = base - h;
        let color = mix(sp.bar, sp.bar_hot, near);
        w.paint_quad(
            gpui::fill(Bounds::new(point(px(o.0 + x - bar_w / 2.), px(o.1 + top)), gpui::size(px(bar_w), px(h))), color)
                .corner_radii(px(bar_w / 2.)),
        );
    }
}

/// A clock face: twelve ticks and a hand that sweeps round as `turn` grows.
fn clock_mark(color: Hsla, soft: Hsla, side: f32, turn: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let c = side / 2.;
            stroke_ring(w, o, (c, c), c - 2., 2.4, color);
            for i in 0..12 {
                let a = i as f32 / 12. * TAU;
                let (r0, r1) = if i % 3 == 0 { (c * 0.64, c * 0.8) } else { (c * 0.72, c * 0.8) };
                stroke_line(w, o, &[(c + r0 * a.cos(), c + r0 * a.sin()), (c + r1 * a.cos(), c + r1 * a.sin())], false, 1.6, soft);
            }
            let a = -PI / 2. + turn * TAU;
            stroke_line(w, o, &[(c, c), (c + c * 0.56 * a.cos(), c + c * 0.56 * a.sin())], false, 2.6, color);
            let a2 = -PI / 2. + turn * TAU / 12. + 2.1;
            stroke_line(w, o, &[(c, c), (c + c * 0.38 * a2.cos(), c + c * 0.38 * a2.sin())], false, 2.6, color);
            dot(w, o, (c, c), 3.6, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Three columns of a podium that grow as `k` rises.
fn podium_mark(color: Hsla, soft: Hsla, side: f32, k: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let bw = side * 0.24;
            let gap = side * 0.08;
            let heights = [0.58 + 0.08 * k, 0.92 + 0.06 * k, 0.4 + 0.16 * k];
            for (i, h) in heights.into_iter().enumerate() {
                let x = side * 0.06 + i as f32 * (bw + gap);
                let hh = side * h.min(0.98);
                fill_polys(w, o, &[rrect(x, side - hh, bw, hh, bw * 0.3)], if i == 1 { color } else { soft });
            }
            dot(w, o, (side * 0.06 + bw * 1.5 + gap, side * (0.02 - 0.06 * k) + side * 0.02), side * 0.0, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Two arcs chasing each other round: the sync mark, turning while sync is on.
fn sync_mark(color: Hsla, side: f32, angle: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let c = side / 2.;
            let r = side / 2. - 2.;
            for k in 0..2 {
                let a0 = angle + k as f32 * PI + 0.35;
                let a1 = a0 + PI - 0.7;
                stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 2., color);
                let (ex, ey) = (c + r * a1.cos(), c + r * a1.sin());
                let (tx, ty) = (-a1.sin(), a1.cos());
                let (nx, ny) = (a1.cos(), a1.sin());
                let hd = side * 0.2;
                fill_polys(
                    w,
                    o,
                    &[vec![(ex + tx * hd, ey + ty * hd), (ex + nx * hd * 0.6, ey + ny * hd * 0.6), (ex - nx * hd * 0.6, ey - ny * hd * 0.6)]],
                    color,
                );
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

fn plus_mark(color: Hsla, side: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (a, z, m) = (side * 0.18, side * 0.82, side / 2.);
            stroke_line(w, o, &[(a, m), (z, m)], false, 1.8, color);
            stroke_line(w, o, &[(m, a), (m, z)], false, 1.8, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

impl Library {
    fn cover_url(&self, v: &Value, keys: &[&str], size: ArtworkSize) -> Option<String> {
        let rt = self.rt.as_deref()?;
        let resolver = crate::library_projection::CoverResolver::new(rt);
        let origin = resolver.provider_reference(v, keys)?;
        resolver.display(&origin, size).filter(|u| !u.trim().is_empty())
    }

    /// The whole library home in the Echo language.
    pub(in crate::provider_library) fn echo_home(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shell = self.shell.as_ref().and_then(|s| s.upgrade());
        let (policy, playing) = shell
            .as_ref()
            .map(|s| {
                let m = &s.read(cx).model;
                (m.bar_motion_ms, m.playback.is_playing)
            })
            .unwrap_or((280, false));
        let frame_at = visual_frame();
        let motion = policy > 120 && !cx.reduce_motion() && frame_at.is_none();
        let k = Kit::new(w, cx);
        let now = Instant::now();
        let lib = self.home.clone();
        let catalog = self.home.as_ref().or(self.pending_catalog.as_ref()).cloned();
        let active_id = catalog.as_ref().and_then(|l| l.active.as_ref()).map(|p| p.id.clone()).unwrap_or_default();
        let phase = format!(
            "{active_id}|{}|{}|{}",
            lib.is_some(),
            lib.as_ref().is_some_and(|l| l.logged_in),
            !self.error.is_empty()
        );

        // Colour: the liked cover, else the first playlist cover, else the portrait.
        let tint = lib.as_ref().and_then(|l| {
            self.cover_url(&l.liked, &COVER_KEYS, ArtworkSize::Grid)
                .or_else(|| l.playlists.iter().find_map(|v| self.cover_url(v, &COVER_KEYS, ArtworkSize::Grid)))
                .or_else(|| self.cover_url(&l.profile, &["avatarUrl", "avatar"], ArtworkSize::Grid))
        });
        let fallback = k.fallback;
        let target = match &tint {
            Some(url) => cover_hues(url, w, cx).ok().map(|hues| (url.clone(), hue_set(&hues, fallback))),
            None => Some((String::new(), hue_set(&[], fallback))),
        };
        let want = Rc::new(Cell::new(false));
        let state = w.use_keyed_state("lib-echo-home", cx, |_, _| HomeState {
            born: Instant::now(),
            enter: Instant::now(),
            key: String::new(),
            tone: None,
            host: Rc::new(Cell::new(0.)),
            shut: None,
        });
        let (enter, clock, hues, host) = state.update(cx, |s, _| {
            if s.key != phase {
                if !s.key.is_empty() {
                    s.enter = now;
                }
                s.key = phase.clone();
            }
            let plain = hue_set(&[], fallback);
            let ts = s.tone.get_or_insert_with(|| ToneFade { key: None, from: plain, to: plain, at: now });
            let sample = |t: &ToneFade| blend_hues(t.from, t.to, cubic_io(t.at.elapsed().as_secs_f32() / TONE_SECS));
            if let Some((key, base)) = target
                && ts.key.as_deref() != Some(key.as_str())
            {
                let fresh = ts.key.is_none() && s.enter.elapsed().as_secs_f32() < 0.1;
                ts.from = if motion && !fresh { sample(ts) } else { base };
                ts.to = base;
                ts.key = Some(key);
                ts.at = now;
            }
            let hues = if motion { sample(ts) } else { ts.to };
            if motion && ts.at.elapsed().as_secs_f32() < TONE_SECS && ts.from != ts.to {
                want.set(true);
            }
            let pace = twilight_ui::nova::pace();
            let enter = if motion && twilight_ui::nova::entrance() { s.enter.elapsed().as_secs_f32() * pace } else { 100. };
            (enter, frame_at.unwrap_or_else(|| s.born.elapsed().as_secs_f32() * pace), hues, s.host.clone())
        });
        if motion && enter < ENTER_END {
            want.set(true);
        }

        // Geometry: the page's own margins, up to 1440 wide.
        let vw = w.viewport_size().width.as_f32();
        let measured = host.get();
        let host_w = if measured > 1. { measured } else { (vw - 280.).max(320.) };
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(20., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(MAX_W)) - 2. * side).max(280.);
        let mo = Mo { on: motion, enter, clock, vh: w.viewport_size().height.as_f32(), want: want.clone() };
        let lx = Lx { k, tn: tone(hues, k.page, k.dark), f: color_field(hues, k.dark), hues, mo, side, cw, playing };

        let mut col = div().w_full().flex().flex_col().pt(px(twilight_ui::nova::space(30.))).pb(px(120.)).font_family(twilight_ui::nova::hei()).text_color(k.ink);
        col = col.child(self.lib_topbar(&lx, &state, w, cx));
        col = col.child(div().mt(px(twilight_ui::nova::space(24.))).child(self.lib_body(&lx, w, cx)));
        col = col.child(Self::lib_footer(&lx));

        let measure = canvas(
            move |b, w, _| {
                let width = b.size.width.as_f32();
                if (host.get() - width).abs() > 0.5 {
                    host.set(width);
                    w.request_layout_retry();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        // Decorative page motion must not keep repainting the library while the
        // window is in the background (e.g. a fullscreen game is focused). The
        // island overlay owns its own frame requests and is unaffected.
        if motion && want.get() && w.is_window_active() {
            w.request_animation_frame();
        }
        // The library's root lays the page's paper beneath this; a second sheet would thicken it.
        div()
            .relative()
            .w_full()
            .min_h_full()
            .when(twilight_ui::nova::sheet() >= 1. && twilight_ui::ActiveThemeState::nova_wallpaper(w, cx).is_none(), |d| d.bg(k.page))
            .child(measure)
            .child(div().w_full().flex().justify_center().child(div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).px(px(side)).child(col)))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Top bar: the page's name, downloads and the source menu
    // -----------------------------------------------------------------------------------------

    fn lib_topbar(&mut self, lx: &Lx, state: &gpui::Entity<HomeState>, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let b = lx.beat();
        let catalog = self.home.as_ref().or(self.pending_catalog.as_ref()).cloned();
        let active = catalog.as_ref().and_then(|l| l.active.clone());
        let signed_ncm = self.ncm_enabled();
        let name = active.as_ref().map(|p| if signed_ncm { "网易云音乐".to_owned() } else { p.name.clone() }).unwrap_or_default();

        let title = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .min_w_0()
            .child(posed(glyph(0, tn.accent, 14.), back(b.lin(0.05, 0.7)).max(0.01), 0., 0.))
            .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(38.))).text_color(k.ink).whitespace_nowrap().child("音乐库"));

        let mut tools = div().flex().items_center().gap(px(10.)).flex_shrink_0();
        if !name.is_empty() {
            let dl_count = self.rt.as_ref().map(|r| r.downloads().counts().0).unwrap_or(0);
            if dl_count > 0 || self.active_supports("createDownload") {
                let text = if dl_count > 0 { format!("下载任务 ({dl_count})") } else { "下载任务".to_owned() };
                tools = tools.child(self.lib_pill(lx, "stream-library-downloads", text, Mark::Download, Look::Soft, true, Box::new(|s, _, cx| s.toggle_downloads(cx)), w, cx));
            }
            tools = tools.child(self.lib_source(lx, state, &name, w, cx));
        }
        let row = div().w_full().min_h(px(46.)).flex().items_center().justify_between().gap(px(20.)).child(title).child(tools);
        rise(row, b.out(0.0, 0.8), 10.)
    }

    /// The source pill and the menu it unfolds.
    fn lib_source(&mut self, lx: &Lx, state: &gpui::Entity<HomeState>, name: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let wash = lx.wash();
        let open = self.menu == Menu::Sources;
        let (hs, hv) = hover("lib-hv-source", &lx.mo, w, cx);
        let flip = glide("lib-source-flip", if open { 1. } else { 0. }, 0.3, &lx.mo, w, cx);
        let lit = hv.max(flip);
        let single = self.ncm_enabled() && self.home.as_ref().is_some_and(|h| h.options.len() < 2);
        let shut = state.clone();
        let (el, _) = ctl("stream-library-source", true, w, cx);
        let trigger = el
            .role(Role::ComboBox)
            .aria_label(format!("音乐库音源：{name}"))
            .aria_expanded(open)
            .h(px(42.))
            .pl(px(14.))
            .pr(px(if single { 18. } else { 12. }))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .cursor_pointer()
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .on_hover(track_hover(&hs))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if s.ncm_enabled() && s.home.as_ref().is_some_and(|h| h.options.len() < 2) {
                    return;
                }
                let just = shut.read(cx).shut.is_some_and(|t| t.elapsed().as_millis() < 400);
                shut.update(cx, |st, _| st.shut = None);
                if just {
                    return;
                }
                s.menu = if s.menu == Menu::Sources { Menu::None } else { Menu::Sources };
                cx.notify();
            }))
            .child(prime_icon("cloud", px(15.), mix(k.mute, tn.accent, lit)))
            .child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, lit)).child(name.to_owned()))
            .when(!single, |d| d.child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6)));
        let mut root = div().relative().flex().flex_col().items_end().child(audit("stream-library-source", trigger));
        if open && let Some(l) = self.home.as_ref().or(self.pending_catalog.as_ref()).cloned() {
            let at = *w.use_keyed_state("lib-source-at", cx, |_, _| Instant::now()).read(cx);
            let mb = lx.mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let active = l.active.as_ref().map(|a| a.id.clone());
            let shut = state.clone();
            let mut menu = div()
                .id("stream-library-source-menu")
                .role(Role::ListBox)
                .aria_label("选择音源")
                .occlude()
                .min_w(px(208.))
                .p(px(8.))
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
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down_out(cx.listener(move |s, _, _, cx| {
                    shut.update(cx, |st, _| st.shut = Some(Instant::now()));
                    s.menu = Menu::None;
                    cx.notify();
                }));
            for (n, opt) in l.options.iter().enumerate() {
                let id = opt.id.clone();
                let chosen = active.as_deref() == Some(id.as_str());
                let key = format!("stream-source-{id}");
                let (es, ehv) = hover(format!("lib-hv-{key}"), &lx.mo, w, cx);
                let tick = glide(format!("lib-tick-{key}"), if chosen { 1. } else { 0. }, 0.32, &lx.mo, w, cx);
                let (el, _) = ctl(key.clone(), true, w, cx);
                let entry = el
                    .role(Role::ListBoxOption)
                    .aria_label(opt.name.clone())
                    .aria_selected(chosen)
                    .h(px(40.))
                    .px(px(12.))
                    .rounded(twilight_ui::nova::rad(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .bg(wash.opacity(ehv.max(0.6 * tick)))
                    .focus_visible(move |s| s.bg(wash))
                    .on_hover(track_hover(&es))
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        s.menu = Menu::None;
                        s.select_source(id.clone(), cx);
                    }))
                    .child(div().w(px(16.)).flex_shrink_0().child(tick_mark(tn.accent, 16., tick, 1.8)))
                    .child(hei(13.5, FontWeight::MEDIUM).flex_1().whitespace_nowrap().text_color(mix(k.ink, tn.accent, ehv.max(tick))).child(opt.name.clone()));
                menu = menu.child(rise(audit(&key, entry), mb.out(0.04 + n as f32 * 0.03, 0.36), 6.));
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            root = root.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(50.))
                    .child(deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(5)),
            );
        }
        root.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Body: the states of the page
    // -----------------------------------------------------------------------------------------

    fn lib_body(&mut self, lx: &Lx, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let catalog = self.home.as_ref().or(self.pending_catalog.as_ref()).cloned();
        let active = catalog.as_ref().and_then(|l| l.active.clone());
        let signed_ncm = self.ncm_enabled();
        let name = active.as_ref().map(|p| if signed_ncm { "网易云音乐".to_owned() } else { p.name.clone() }).unwrap_or_default();
        if !self.error.is_empty() {
            let message = self.error.clone();
            return self.lib_notice(
                lx,
                "音乐库暂时打不开",
                &message,
                Some(("stream-retry", "重试", Box::new(|s: &mut Library, _: &mut Window, cx: &mut Context<Library>| s.load(None, true, cx)))),
                w,
                cx,
            );
        }
        let Some(l) = self.home.clone() else {
            return self.lib_ghost(lx);
        };
        if active.is_none() {
            return self.lib_notice(lx, "暂无可用的音乐库音源", "启用一个音乐平台插件后，个人音乐库会出现在这里。", None, w, cx);
        }
        if !l.logged_in {
            let title = format!("登录{name}以查看音乐库");
            return self.lib_notice(
                lx,
                &title,
                "登录后，你喜欢的音乐、创建和收藏的歌单都会汇集在这里。",
                Some(("stream-login", "去登录", Box::new(|s: &mut Library, _: &mut Window, _: &mut Context<Library>| (s.signal)(Signal::Login)))),
                w,
                cx,
            );
        }
        let mut col = div().w_full().flex().flex_col();
        col = col.child(self.lib_stage(lx, &l, &name, w, cx));
        if signed_ncm {
            col = col.child(div().mt(px(twilight_ui::nova::space(28.))).child(self.lib_shortcuts(lx, w, cx)));
        }
        col = col.child(div().mt(px(twilight_ui::nova::space(64.))).child(self.lib_playlists(lx, &l, w, cx)));
        if self.active_supports("fetchSavedAlbums") || self.active_supports("fetchSavedArtists") {
            col = col.child(div().mt(px(twilight_ui::nova::space(72.))).child(self.lib_saved(lx, w, cx)));
        }
        if signed_ncm && self.rt.is_some() {
            col = col.child(div().mt(px(twilight_ui::nova::space(64.))).child(self.lib_sync(lx, w, cx)));
        }
        col.into_any_element()
    }

    /// A quiet panel for the states without a library: an error, no source, signed out.
    fn lib_notice(&mut self, lx: &Lx, title: &str, body: &str, act: Option<(&'static str, &'static str, Act)>, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let f = lx.f;
        let b = lx.beat();
        let mut marks = div().h(px(64.)).flex().items_end().gap(px(12.));
        for (i, (kind, side)) in [(0usize, 34.), (1, 46.), (3, 30.)].into_iter().enumerate() {
            let pk = back(b.lin(0.25 + i as f32 * 0.09, 0.7));
            marks = marks.child(posed(glyph(kind, tn.set()[i].0, side), pk.max(0.01), 0., 0.));
        }
        let mut panel = div()
            .relative()
            .w_full()
            .min_h(px(360.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(f.bg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(32.))
            .py(px(64.))
            .child(marks)
            .child(hei(24., FontWeight::BOLD).mt(px(26.)).text_color(f.text).text_center().child(title.to_owned()))
            .child(hei(14., FontWeight::MEDIUM).mt(px(8.)).max_w(px(520.)).text_color(f.soft).text_center().child(body.to_owned()));
        if let Some((id, text, act)) = act {
            let pill = self.lib_pill(lx, id, text.to_owned(), Mark::None, Look::FieldSolid, true, act, w, cx);
            panel = panel.child(div().mt(px(26.)).child(rise(div().child(pill), b.out(0.5, 0.9), 10.)));
        }
        let _ = k;
        rise(panel, b.out(0.1, 0.9), 16.)
    }

    /// The library while it loads: the stage and covers as soft blocks breathing in a wave.
    fn lib_ghost(&self, lx: &Lx) -> AnyElement {
        let k = lx.k;
        let pulse = |i: usize| {
            if lx.mo.on {
                lx.mo.want.set(true);
                0.5 + 0.5 * (lx.mo.clock * 2.6 - i as f32 * 0.5).sin()
            } else {
                0.5
            }
        };
        let block = |i: usize| mix(k.field, k.ink, if k.dark { 0.05 } else { 0.035 } * (0.6 + 0.4 * pulse(i)));
        let cols = (((lx.cw + GAP) / (twilight_ui::nova::tile(160.) + GAP)).floor() as usize).clamp(2, 7);
        let side = ((lx.cw - GAP * (cols - 1) as f32) / cols as f32).floor();
        let mut grid = div().w_full().flex().gap(px(GAP)).mt(px(28.));
        for i in 0..cols {
            grid = grid.child(
                div()
                    .w(px(side))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().size(px(side)).rounded(twilight_ui::nova::rad(18.)).bg(block(i + 1)))
                    .child(div().w(relative(0.7)).h(px(12.)).rounded_full().bg(block(i + 2)))
                    .child(div().w(relative(0.4)).h(px(9.)).rounded_full().bg(block(i + 3))),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .on_children_prepainted(record("stream-library-loading"))
            .child(div().w_full().h(px(340.)).rounded(twilight_ui::nova::rad(RADIUS)).bg(block(0)))
            .child(div().mt(px(twilight_ui::nova::space(64.))).w(px(180.)).h(px(18.)).rounded_full().bg(block(1)))
            .child(grid)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

    fn lib_stage(&mut self, lx: &Lx, l: &Arc<ProviderLibrary>, provider: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lx.f;
        let b = lx.beat();
        let cw = lx.cw;
        let wide = cw >= 820.;
        let signed_ncm = self.ncm_enabled();
        let has_liked = !l.liked.is_null();
        let nickname = {
            let n = string(&l.profile, "nickname");
            if n.trim().is_empty() { "我的音乐".to_owned() } else { n }
        };
        let signature = string(&l.profile, "signature");
        let liked_count = l.liked["trackCount"].as_u64().unwrap_or(0);
        let liked_name = {
            let n = string(&l.liked, "name");
            if n.trim().is_empty() { "我喜欢的音乐".to_owned() } else { n }
        };
        let avatar = self.cover_url(&l.profile, &["avatarUrl", "avatar"], ArtworkSize::Row);
        let cover = has_liked.then(|| self.cover_url(&l.liked, &COVER_KEYS, ArtworkSize::Grid)).flatten();
        let heart_mode = signed_ncm && self.active_supports("fetchIntelligenceList");

        // Geometry.
        let pad = if wide { 44. } else { 28. };
        let band = if wide { BAND } else { BAND_NARROW };
        let s = if wide { (cw * 0.19).clamp(188., 236.) } else { 112. };
        let record_room = if wide { s * 0.44 + s * 0.47 - s / 2. } else { 0. };
        let cover_x = cw - pad - s - record_room;
        let words_w = if wide { cover_x - pad - 40. } else { cw - 2. * pad };
        let cover_y = if wide { 46. } else { pad };

        // Words: the kicker, the portrait and name, the signature.
        let kicker = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .min_w_0()
            .child(glyph(0, f.pill, 10.))
            .child(hei(13., FontWeight::SEMIBOLD).text_color(f.soft).whitespace_nowrap().child("个人音乐库"))
            .when(!provider.is_empty(), |d| {
                d.child(div().w(px(3.)).h(px(3.)).rounded_full().bg(f.soft).flex_shrink_0())
                    .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).min_w_0().truncate().child(provider.to_owned()))
            });
        let face = 64.;
        let portrait = div()
            .relative()
            .size(px(face))
            .flex_shrink_0()
            .rounded_full()
            .bg(f.plate)
            .border_2()
            .border_color(f.text.opacity(0.24))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .child(hei(26., FontWeight::BOLD).text_color(f.text).child(initial(&nickname)))
            .when_some(avatar, |d, u| {
                d.child(img(twilight_ui::resolve_image_source(&u)).absolute().inset_0().size_full().rounded_full().object_fit(ObjectFit::Cover))
            });
        let ts = headline_size(&nickname, (words_w - face - 20.).max(160.), if wide { &[44., 40., 36., 32., 28.] } else { &[30., 27., 24., 22.] });
        let name_block = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(4.))
            .child(hei(ts, FontWeight::BOLD).line_height(px((ts * twilight_ui::nova::leading(1.2)).round())).text_color(f.text).line_clamp(1).child(nickname.clone()))
            .when(!signature.trim().is_empty(), |d| d.child(hei(14., FontWeight::MEDIUM).text_color(f.soft).line_clamp(1).child(signature.clone())));
        let who = div()
            .flex()
            .items_center()
            .gap(px(20.))
            .min_w_0()
            .child(posed(portrait, 0.86 + 0.14 * back(b.lin(0.1, 0.8)), 0., 0.))
            .child(name_block);

        // Figures, counting up on entrance; follows and fans open their lists.
        let marks = [f.pill, f.ink, f.ink2, f.pill];
        let mut items: Vec<(Option<&'static str>, u64, &'static str, Option<bool>)> = Vec::new();
        if has_liked {
            items.push((None, liked_count, "首喜欢", None));
        }
        items.push((None, l.playlists.len() as u64, "个歌单", None));
        if signed_ncm {
            items.push((Some("ncm-follows"), l.profile["follows"].as_u64().unwrap_or(0), "关注", Some(false)));
            items.push((Some("ncm-followeds"), l.profile["followeds"].as_u64().unwrap_or(0), "粉丝", Some(true)));
        }
        let mut figures = div().flex().flex_wrap().items_end().gap_x(px(30.)).gap_y(px(10.));
        for (i, (id, value, unit, social)) in items.into_iter().enumerate() {
            let shown = (value as f64 * b.out(0.22 + i as f32 * 0.07, 1.5) as f64).round() as u64;
            let gk = back(b.lin(0.24 + i as f32 * 0.07, 0.6));
            let inner = |hv: f32| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(posed(glyph(i, marks[i % 4], 9.), gk.max(0.01) * (1. + 0.3 * hv), 0., 0.))
                    .child(figure(twilight_ui::nova::title(24.), FontWeight::SEMIBOLD).text_color(f.text).child(grouped(shown)))
                    .child(hei(13., FontWeight::MEDIUM).text_color(mix(f.soft, f.text, hv)).child(unit))
            };
            let cell = match (id, social) {
                (Some(id), Some(fans)) => {
                    let (hs, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
                    let (el, _) = ctl(id, true, w, cx);
                    let el = el
                        .role(Role::Button)
                        .aria_label(format!("{value} {unit}"))
                        .cursor_pointer()
                        .px(px(10.))
                        .mx(px(-10.))
                        .py(px(6.))
                        .my(px(-6.))
                        .rounded(twilight_ui::nova::rad(14.))
                        .bg(f.text.opacity(0.1 * hv))
                        .focus_visible(move |s| s.border_2().border_color(f.text.opacity(0.6)))
                        .on_hover(track_hover(&hs))
                        .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                            s.stage(if fans { Stage::Followers } else { Stage::Follows }, Value::Null, cx)
                        }))
                        .child(inner(hv));
                    waudit(id, el).into_any_element()
                }
                _ => inner(0.).into_any_element(),
            };
            figures = figures.child(rise(div().child(cell), b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }

        // Actions.
        let mut pills = div().flex().flex_wrap().items_center().gap(px(10.));
        let mut n = 0usize;
        let mut add = |el: AnyElement| {
            let kk = b.out(0.42 + n as f32 * 0.05, 0.9);
            n += 1;
            rise(div().child(el), kk, 12.)
        };
        if has_liked {
            let card = l.liked.clone();
            let id = if signed_ncm { "ncm-liked-play" } else { "stream-liked-play" };
            let act: Act = if signed_ncm {
                Box::new(move |s, _, cx| {
                    s.sections.play_first = true;
                    s.section_songs(NcmSongs::Liked(false), card.clone(), cx);
                })
            } else {
                Box::new(move |s, _, cx| {
                    s.sections.play_first = true;
                    s.open(card.clone(), cx);
                })
            };
            let el = self.lib_pill(lx, id, "播放全部".into(), Mark::Play, Look::FieldSolid, liked_count > 0 || !signed_ncm, act, w, cx);
            pills = pills.child(add(el));
        }
        if heart_mode {
            let el = self.lib_pill(lx, "ncm-heart-mode", "心动模式".into(), Mark::Heart, Look::FieldGhost, true, Box::new(|s, _, cx| s.start_heart_mode(None, cx)), w, cx);
            pills = pills.child(add(el));
        }
        // Liked folders, when the platform keeps several.
        if l.liked_playlists.len() > 1 {
            for (idx, folder) in l.liked_playlists.iter().enumerate() {
                let chosen = folder["id"] == l.liked["id"];
                let fname = folder["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("默认收藏夹").to_owned();
                let el = self.lib_chip(
                    lx,
                    &format!("stream-liked-picker-{idx}"),
                    fname,
                    chosen,
                    true,
                    Box::new(move |s, _, cx| {
                        if let Some(home) = &mut s.home {
                            Arc::make_mut(home).select_liked_playlist(idx);
                            cx.notify();
                        }
                    }),
                    w,
                    cx,
                );
                pills = pills.child(add(el));
            }
        }
        if !has_liked && !signed_ncm {
            pills = pills.child(hei(13., FontWeight::MEDIUM).text_color(f.soft).child("这个平台未提供“我喜欢”列表。"));
        }

        // The sleeve: the liked cover, which opens the list; its record slides out behind it.
        let mut sleeve_el: Option<AnyElement> = None;
        if has_liked {
            let (cv_state, cv) = hover("lib-hv-liked-cover", &lx.mo, w, cx);
            let open_card = l.liked.clone();
            let liked_id = if signed_ncm { "ncm-liked-card" } else { "stream-liked-list" };
            let radius = if wide { 18. } else { 14. };
            let art = match &cover {
                Some(url) => img(twilight_ui::resolve_image_source(url)).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).into_any_element(),
                None => div()
                    .size_full()
                    .rounded(px(radius))
                    .bg(mix(f.bg, f.ink, 0.35))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(prime_icon("heart-fill", px(s * 0.26), f.text))
                    .into_any_element(),
            };
            let disc = (s * 0.26).clamp(36., 56.);
            let (el, _) = ctl(liked_id, true, w, cx);
            let sleeve = el
                .role(Role::Button)
                .aria_label(format!("打开{liked_name}"))
                .relative()
                .size(px(s))
                .rounded(px(radius))
                .cursor_pointer()
                .focus_visible(move |st| st.border_2().border_color(f.text))
                .on_hover(track_hover(&cv_state))
                .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                    if s.ncm_enabled() {
                        s.section_songs(NcmSongs::Liked(false), open_card.clone(), cx);
                    } else {
                        s.open(open_card.clone(), cx);
                    }
                }))
                .shadow(vec![BoxShadow {
                    color: hex(0x000000).opacity(0.18 + 0.1 * cv),
                    offset: point(px(0.), px(14. + 6. * cv)),
                    blur_radius: px(34.),
                    spread_radius: px(-8.),
                    inset: false,
                }])
                .child(art)
                .child(div().absolute().inset_0().rounded(px(radius)).bg(hex(0x000000).opacity(0.16 * cv)))
                .child(
                    div()
                        .absolute()
                        .right(px(12.))
                        .bottom(px(12.))
                        .size(px(disc))
                        .rounded_full()
                        .bg(f.pill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.0_f32.max(cv))
                        .child(posed(arrow(f.on_pill, 1.6).w(px(disc * 0.34)).h(px(disc * 0.24)), 1., 2. * cv, 0.)),
                );
            let caption = div()
                .mt(px(14.))
                .w(px(s))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(prime_icon("heart-fill", px(12.), f.pill))
                .child(
                    div()
                        .on_children_prepainted(move |bb, _, cx| {
                            if !signed_ncm {
                                twilight_ui::audit::record("stream-liked-open".into(), bb, cx)
                            }
                        })
                        .min_w_0()
                        .child(hei(13., FontWeight::SEMIBOLD).text_color(f.text).truncate().child(liked_name.clone())),
                );
            let lift = if wide { -6. * cv } else { 0. };
            let enter = b.out(0.2, 1.1);
            sleeve_el = Some(
                rise(
                    div().flex().flex_col().child(waudit(liked_id, posed(sleeve, 1. + 0.015 * cv, 0., lift))).when(wide, |d| d.child(caption)),
                    enter,
                    18.,
                ),
            );
        }

        // The canvas under everything: the record and the skyline.
        let (_, stage_hv) = hover("lib-hv-stage", &lx.mo, w, cx);
        let slide_in = if lx.mo.on { b.out(0.55, 1.4) } else { 1. };
        let liked_hv = if has_liked { hover("lib-hv-liked-cover", &lx.mo, w, cx).1 } else { 0. };
        let pulse = glide("lib-pulse", if lx.playing { 1. } else { 0. }, 0.8, &lx.mo, w, cx);
        let spin_rate = 0.12 + 0.88 * pulse;
        let spin = lx.mo.loop_clock() * 1.6 * spin_rate;
        let stage_visible = -self.library_scroll.offset().y.as_f32() < 560.;
        if lx.mo.on && stage_visible && ((pulse > 0.001 && twilight_ui::nova::ambient()) || stage_hv > 0.) {
            lx.mo.want.set(true);
        }
        let disc_color = mix(hex(0x111114), f.bg, if lx.k.dark { 0.1 } else { 0.12 });
        let sp = StagePaint {
            record: wide && has_liked,
            cover_x,
            cover_y,
            s,
            slide: (slide_in * (0.86 + 0.14 * liked_hv)).min(1.),
            spin,
            disc: disc_color,
            groove: hex(0xffffff).opacity(0.06),
            sheen: hex(0xffffff).opacity(0.05),
            label: f.pill,
            label_mark: f.on_pill,
            band,
            bar: f.text.opacity(if f.light { 0.2 } else { 0.17 }),
            bar_hot: f.pill,
            grow_t: if lx.mo.on { b.t.unwrap_or(100.) } else { 100. },
            pulse,
            clock: lx.mo.loop_clock(),
        };
        let levels = Rc::new(skyline(&l.playlists, &nickname));
        let paint = canvas(|_, _, _| (), move |bounds, _, w, _| paint_home_stage(w, bounds, &sp, &levels)).absolute().inset_0();

        let words = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(rise(kicker, b.out(0.05, 0.8), 10.))
            .child(div().mt(px(18.)).child(rise(who, b.out(0.1, 0.9), 14.)))
            .child(div().mt(px(26.)).child(figures))
            .child(div().mt(px(26.)).child(pills));
        let stage_id = "stream-library-stage";
        let mut stage = div()
            .id(stage_id)
            .relative()
            .w_full()
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(f.bg)
            .overflow_hidden()
            .on_hover(move |_, w, _| w.refresh())
            .on_mouse_move(|_, w, _| w.refresh())
            .child(paint);
        if wide {
            stage = stage.min_h(px(cover_y + s + 54. + band + 24.)).child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .items_start()
                    .pt(px(cover_y))
                    .pb(px(band + 34.))
                    .pl(px(pad))
                    .child(div().w(px(words_w)).min_w_0().child(words))
                    .child(div().absolute().left(px(cover_x)).top(px(cover_y)).children(sleeve_el)),
            );
        } else {
            stage = stage.child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .flex_col()
                    .pt(px(pad))
                    .pb(px(band + 30.))
                    .px(px(pad))
                    .when_some(sleeve_el, |d, el| d.child(div().mb(px(22.)).child(el)))
                    .child(words),
            );
        }
        let stage = div().on_children_prepainted(record("stream-library-stage")).child(stage);
        rise(stage, b.out(0.0, 1.0), 22.)
    }

    // -----------------------------------------------------------------------------------------
    // Shortcuts
    // -----------------------------------------------------------------------------------------

    fn lib_shortcuts(&mut self, lx: &Lx, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tn = lx.tn;
        let b = lx.beat();
        let narrow = lx.cw < 640.;
        let recent_source = self.home.as_ref().and_then(|l| l.active.as_ref()).map(|p| p.id.clone()).unwrap_or_else(|| "ncm".into());
        let tiles: [(&'static str, &'static str, &'static str, Hsla, Hsla, u8, Act); 2] = [
            (
                "ncm-recent",
                "最近播放",
                "回顾您最近的音乐足迹",
                tn.a,
                tn.on_a,
                0,
                Box::new(move |s, _, cx| s.section_songs(NcmSongs::Recent(recent_source.clone()), json!({"id":"recent","name":"最近播放"}), cx)),
            ),
            (
                "ncm-ranking",
                "听歌排行",
                "探索您的最常播放榜单",
                tn.b,
                tn.on_b,
                1,
                Box::new(|s, _, cx| s.section_songs(NcmSongs::Ranking, json!({"id":"ranking","name":"听歌排行"}), cx)),
            ),
        ];
        let mut row = div().w_full().flex().gap(px(20.)).when(narrow, |d| d.flex_col());
        for (i, (id, title, sub, bg, fg, kind, act)) in tiles.into_iter().enumerate() {
            let (hs, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
            if lx.mo.on && hv > 0.001 {
                lx.mo.want.set(true);
            }
            let side = 76.;
            let art: AnyElement = if kind == 0 {
                let turn = lx.mo.clock * 0.05 * hv + hv * 0.22;
                clock_mark(fg, fg.opacity(0.5), side, turn).into_any_element()
            } else {
                podium_mark(fg, fg.opacity(0.5), side, hv).into_any_element()
            };
            let (el, _) = ctl(id, true, w, cx);
            let tile = el
                .role(Role::Button)
                .aria_label(title)
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(148.))
                .rounded(twilight_ui::nova::rad(RADIUS))
                .bg(bg)
                .overflow_hidden()
                .cursor_pointer()
                .px(px(28.))
                .py(px(24.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(20.))
                .focus_visible(move |s| s.border_2().border_color(fg))
                .on_hover(track_hover(&hs))
                .on_click(cx.listener(move |s, _: &ClickEvent, w, cx| act(s, w, cx)))
                .child(
                    div()
                        .absolute()
                        .right(px(-40. + 10. * hv))
                        .bottom(px(-60. + 6. * hv))
                        .size(px(180.))
                        .rounded_full()
                        .bg(fg.opacity(0.07 + 0.03 * hv)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(hei(22., FontWeight::BOLD).line_height(px(30.)).text_color(fg).child(title))
                        .child(hei(13., FontWeight::MEDIUM).mt(px(4.)).text_color(fg.opacity(0.74)).truncate().child(sub))
                        .child(div().mt(px(18.)).child(posed(arrow(fg, 1.6).w(px(26.)).h(px(12.)), 1., 8. * hv, 0.))),
                )
                .child(posed(art, 1. + 0.06 * hv, 0., -3. * hv));
            let tile = waudit(id, posed(tile, 1. + 0.012 * hv, 0., -2. * hv)).flex_1().min_w_0();
            row = row.child(rise(tile, b.out(0.5 + i as f32 * 0.08, 0.9), 16.));
        }
        row.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Playlists
    // -----------------------------------------------------------------------------------------

    fn lib_heading(lx: &Lx, b: &Beat, mark: (usize, Hsla), title: &str, aside: Option<String>, right: Option<AnyElement>) -> AnyElement {
        let k = lx.k;
        let dk = back(b.lin(0.0, 0.7));
        let mut left = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .child(posed(glyph(mark.0, mark.1, 14.), dk.max(0.01), 0., 0.))
            .child(hei(twilight_ui::nova::title(22.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(30.))).text_color(k.ink).whitespace_nowrap().child(title.to_owned()));
        if let Some(aside) = aside {
            left = left.child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(k.mute).truncate().child(aside));
        }
        let mut row = div().w_full().flex().items_center().justify_between().gap(px(20.)).child(rise(left, b.out(0.0, 0.9), 14.));
        if let Some(right) = right {
            row = row.child(rise(div().flex_shrink_0().child(right), b.out(0.1, 0.9), 14.));
        }
        row.into_any_element()
    }

    fn lib_playlists(&mut self, lx: &Lx, l: &Arc<ProviderLibrary>, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let (b, probe) = seen("lib-seen-playlists", &lx.mo, w, cx);
        let create = self
            .active_supports("createPlaylist")
            .then(|| self.lib_pill(lx, "stream-ncm-create", "创建歌单".into(), Mark::Plus, Look::Soft, true, Box::new(|s, w, cx| s.ncm_begin(Request::Create, None, w, cx)), w, cx));
        let head = Self::lib_heading(lx, &b, (1, tn.b), "我的歌单", Some(format!("{} 个在线列表", l.playlists.len())), create);

        // Tabs: a segmented control whose highlight glides to the chosen part.
        let counts = [
            (Category::All, "全部", l.playlists.len()),
            (Category::Created, "我创建的", l.playlists.iter().filter(|v| v["owned"] == true).count()),
            (Category::Saved, "我收藏的", l.playlists.iter().filter(|v| v["owned"] == false).count()),
        ];
        let widths: Vec<f32> = counts.iter().map(|(_, n, c)| text_width(n, 13.5) + text_width(&c.to_string(), 12.) + 46.).collect();
        let chosen = counts.iter().position(|(c, _, _)| *c == self.category).unwrap_or(0);
        let x_target: f32 = widths[..chosen].iter().sum::<f32>() + 4. * chosen as f32;
        let x = glide("lib-tabs-x", x_target, 0.42, &lx.mo, w, cx);
        let wv = glide("lib-tabs-w", widths[chosen], 0.42, &lx.mo, w, cx);
        let mut tabs = div()
            .relative()
            .p(px(4.))
            .rounded_full()
            .bg(k.field)
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().absolute().top(px(4.)).left(px(4. + x)).w(px(wv)).h(px(36.)).rounded_full().bg(tn.accent));
        for (i, (cat, name, count)) in counts.into_iter().enumerate() {
            let on = i == chosen;
            let id = format!("stream-tab-{name}");
            let (hs, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
            let ck = glide(format!("lib-tab-on-{name}"), if on { 1. } else { 0. }, 0.36, &lx.mo, w, cx);
            let fg = mix(mix(k.soft, k.ink, hv), tn.on_accent, ck);
            let (el, _) = ctl(id.clone(), true, w, cx);
            let el = el
                .role(Role::Tab)
                .aria_selected(on)
                .aria_label(format!("{name} {count}"))
                .relative()
                .w(px(widths[i]))
                .h(px(36.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .cursor_pointer()
                .focus_visible(move |s| s.border_2().border_color(tn.accent))
                .on_hover(track_hover(&hs))
                .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                    s.category = cat;
                    s.visible = 48;
                    cx.notify()
                }))
                .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child(name))
                .child(figure(12., FontWeight::MEDIUM).text_color(fg.opacity(0.72)).child(count.to_string()));
            tabs = tabs.child(audit(&id, el));
        }
        let hint = hei(12., FontWeight::MEDIUM).text_color(k.mute).child("拖动歌单排序（触屏需长按）；键盘可用 Alt + ↑ / ↓ 调整。");
        let narrow = lx.cw < 760.;
        let bar = div()
            .mt(px(22.))
            .w_full()
            .flex()
            .gap(px(14.))
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.items_center().justify_between())
            .child(tabs)
            .child(hint);

        // The grid (row-virtualized against the scroll viewport so off-screen cards
        // do not pay per-frame render, layout, text-shaping or paint cost).
        let cols = (((lx.cw + GAP) / (twilight_ui::nova::tile(160.) + GAP)).floor() as usize).clamp(2, 8);
        let side = ((lx.cw - GAP * (cols - 1) as f32) / cols as f32).floor();
        let row_gap = 34.;
        let card_h = side + 80.;
        let row_stride = card_h + row_gap;
        let matching: Vec<usize> = l
            .playlists
            .iter()
            .enumerate()
            .filter_map(|(ix, card)| accepts(self.category, card).then_some(ix))
            .collect();
        let count = matching.len();
        let shown_len = count.min(self.visible);
        let total_rows = shown_len.div_ceil(cols);
        let grid_top_cell = w
            .use_keyed_state("lib-playlists-grid-top", cx, |_, _| Rc::new(Cell::new(None::<f32>)))
            .read(cx)
            .clone();
        let (first_row, last_row) = grid_visible_rows(grid_top_cell.get(), lx.mo.vh, total_rows, row_stride);
        let vh = lx.mo.vh;
        let top_probe = canvas(
            move |b, w, _| {
                let y = b.origin.y.as_f32();
                grid_top_cell.set(Some(y));
                let next = grid_visible_rows(Some(y), vh, total_rows, row_stride);
                if next != (first_row, last_row) {
                    w.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_0();
        let mut grid = div().relative().w_full().mt(px(26.)).flex().flex_col().child(top_probe);
        if first_row > 0 {
            grid = grid.child(div().w_full().h(px(first_row as f32 * row_stride)).flex_shrink_0());
        }
        for r in first_row..last_row {
            let start = r * cols;
            let end = (start + cols).min(shown_len);
            let mut row_el = div()
                .w_full()
                .h(px(card_h))
                .flex_shrink_0()
                .flex()
                .gap_x(px(GAP));
            if r + 1 < total_rows {
                row_el = row_el.mb(px(row_gap));
            }
            for (slot, &ix) in matching[start..end].iter().enumerate() {
                let drawn = start + slot;
                let order = drawn.min(cols * 2) as f32;
                let kin = b.out(0.14 + order * 0.045, 0.95);
                row_el = row_el.child(self.lib_card(lx, &l.playlists[ix], side, kin, w, cx));
            }
            grid = grid.child(row_el);
        }
        if last_row < total_rows {
            let rem = total_rows - last_row;
            let tail_h = rem as f32 * row_stride - row_gap;
            if tail_h > 0. {
                grid = grid.child(div().w_full().h(px(tail_h)).flex_shrink_0());
            }
        }
        let mut body = div().w_full().flex().flex_col().child(grid);
        if let Some(e) = l.order_error.as_ref() {
            body = body.child(hei(13., FontWeight::MEDIUM).mt(px(16.)).text_color(hex(0xe5484d)).child(e.clone()));
        }
        if count > self.visible {
            let el = self.lib_pill(
                lx,
                "stream-more-cards",
                format!("加载更多 · 还有 {} 个", count - self.visible),
                Mark::None,
                Look::Soft,
                true,
                Box::new(|s, _, cx| {
                    s.visible += 48;
                    cx.notify();
                }),
                w,
                cx,
            );
            body = body.child(div().mt(px(34.)).w_full().flex().justify_center().child(el));
        }
        if count == 0 {
            let text = if self.active_supports("createPlaylist") { "点击右上角「创建歌单」开始整理在线音乐" } else { "当前账号还没有可展示的在线歌单" };
            body = body.child(self.lib_empty(lx, &b, "暂无在线歌单", text));
        }
        div().relative().w_full().child(probe).child(head).child(rise(bar, b.out(0.08, 0.9), 12.)).child(body).into_any_element()
    }

    /// A playlist as a cover on a plate in its own colour. On hover the cover lifts off the
    /// plate, a play disc rises in its corner and the more button appears.
    fn lib_card(&mut self, lx: &Lx, v: &Value, side: f32, k_in: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let pid = label(&v["id"]);
        let key = format!("stream-card-{pid}");
        let (state, hv) = hover(format!("lib-hv-{key}"), &lx.mo, w, cx);
        let url = self.cover_url(v, &COVER_KEYS, ArtworkSize::Grid);
        let hue = url.as_deref().and_then(|u| cover_hues(u, w, cx).ok()).and_then(|h| h.first().copied()).unwrap_or(lx.hues[0]);
        let plate = field_at(hue, if k.dark { 0.66 } else { 0.62 } + if sunny(hue) { 0.1 } else { 0. }, 0.13);
        let name = string(v, "name");
        let owned = match v["owned"].as_bool() {
            Some(true) => " · 我创建的",
            Some(false) => " · 收藏",
            None => "",
        };
        let meta = format!("{} 首{owned}", v["trackCount"].as_u64().unwrap_or_default());
        let radius = 18.;
        let lift = 9. * hv;

        // Play from the cover.
        let play_card = v.clone();
        let pkey = format!("stream-card-play-{pid}");
        let (ps, phv) = hover(format!("lib-hv-{pkey}"), &lx.mo, w, cx);
        let (pel, pfocus) = ctl(pkey.clone(), true, w, cx);
        let pring = pfocus.is_focused(w) && w.last_input_was_keyboard();
        let reveal = hv.max(if pring { 1. } else { 0. });
        let disc = (side * 0.24).clamp(38., 50.);
        let play = pel
            .role(Role::Button)
            .aria_label(format!("播放 {name}"))
            .size(px(disc))
            .rounded_full()
            .bg(mix(tn.accent, mix(tn.accent, hex(0x000000), 0.2), phv))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .focus_visible(move |s| s.border_2().border_color(tn.on_accent))
            .on_hover(track_hover(&ps))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                s.sections.play_first = true;
                s.open(play_card.clone(), cx);
            }))
            .when(reveal > 0.001, |d| {
                d.child(posed(play_pause_mark(tn.on_accent, disc * 0.32, 0.), 1., disc * 0.03, 0.))
            });
        let play = div()
            .absolute()
            .right(px(12.))
            .bottom(px(12.))
            .child(waudit(pkey, posed(play.opacity(reveal), 0.7 + 0.3 * reveal + 0.06 * phv, 0., 10. * (1. - reveal))));

        // The more button, for platforms that manage playlists.
        let more = self.active_supports("deletePlaylist").then(|| {
            let mkey = format!("stream-ncm-more-{pid}");
            let (ms, mhv) = hover(format!("lib-hv-{mkey}"), &lx.mo, w, cx);
            let (mel, mfocus) = ctl(mkey.clone(), true, w, cx);
            let mring = mfocus.is_focused(w) && w.last_input_was_keyboard();
            let card = v.clone();
            let key_card = v.clone();
            let show = hv.max(if mring { 1. } else { 0. });
            let el = mel
                .role(Role::Button)
                .aria_label(format!("更多操作：{name}"))
                .size(px(34.))
                .rounded_full()
                .bg(mix(hex(0x000000).opacity(0.36), hex(0x000000).opacity(0.58), mhv))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .focus_visible(|s| s.border_2().border_color(hex(0xffffff)))
                .on_hover(track_hover(&ms))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.ncm_menu(card.clone(), e.position(), cx)
                }))
                .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        s.ncm_menu(key_card.clone(), w.mouse_position(), cx)
                    }
                }))
                .child(prime_icon("ellipsis-h", px(14.), hex(0xffffff)));
            div().absolute().top(px(10.)).right(px(10.)).child(waudit(mkey, el.opacity(show)))
        });

        let art = div()
            .relative()
            .size(px(side))
            .child(div().absolute().inset_0().rounded(px(radius)).bg(plate).opacity(hv.max(0.)))
            .child(posed(
                div()
                    .relative()
                    .size(px(side))
                    .rounded(px(radius))
                    .overflow_hidden()
                    .bg(mix(lx.k.field, plate, 0.35))
                    .when(url.is_none(), |d| {
                        d.flex().items_center().justify_center().child(hei(side * 0.3, FontWeight::BOLD).text_color(lx.k.page).child(initial(&name)))
                    })
                    .when_some(url, |d, u| d.child(img(twilight_ui::resolve_image_source(&u)).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover)))
                    .child(play)
                    .children(more),
                1.,
                -lift,
                -lift,
            ));

        let item = v.clone();
        let context_card = v.clone();
        let source = pid.clone();
        let key_id = pid.clone();
        let target = pid.clone();
        let accent = tn.accent;
        let ncm = self.ncm_enabled();
        let focus_key = format!("streaming-focus-{key}");
        let focus = w.use_keyed_state(SharedString::from(focus_key), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let ring = focus.is_focused(w) && w.last_input_was_keyboard();
        let el = div()
            .id(SharedString::from(key.clone()))
            .track_focus(&focus.tab_stop(true))
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(name.clone())
            .w(px(side))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(radius + 4.))
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_drag(DraggedPlaylist { id: source, name: name.clone() }, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .drag_over::<DraggedPlaylist>(move |d, _, _, _| d.bg(accent.opacity(0.1)))
            .on_drop(cx.listener(move |s, drag: &DraggedPlaylist, _, cx| s.move_card(&drag.id, &target, cx)))
            .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.modifiers.alt && matches!(e.keystroke.key.as_str(), "up" | "down") {
                    s.step_card(&key_id, if e.keystroke.key == "up" { -1 } else { 1 }, cx);
                    cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| s.open(item.clone(), cx)))
            .when(ncm, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &gpui::MouseDownEvent, _, cx| {
                        s.ncm_menu(context_card.clone(), e.position, cx);
                        cx.stop_propagation();
                    }),
                )
            })
            .child(art)
            .child(
                hei(15., FontWeight::MEDIUM)
                    .line_height(px(22.))
                    .mt(px(14.))
                    .text_color(mix(k.ink, tn.accent, hv * 0.8))
                    .line_clamp(2)
                    .child(name),
            )
            .child(hei(12., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(k.mute).truncate().child(meta))
            .when(ring, |d| d.child(div().absolute().inset(px(-6.)).rounded(px(radius + 6.)).border_2().border_color(accent.opacity(0.7))));
        rise(audit(&key, div().relative().child(el)), k_in, 20.)
    }

    fn lib_empty(&self, lx: &Lx, b: &Beat, title: &str, body: &str) -> AnyElement {
        let k = lx.k;
        let set = lx.tn.set();
        let mut marks = div().h(px(48.)).flex().items_end().gap(px(10.));
        for (i, (kind, side)) in [(0usize, 26.), (1, 36.), (3, 24.)].into_iter().enumerate() {
            let pk = back(b.lin(0.3 + i as f32 * 0.09, 0.7));
            marks = marks.child(posed(glyph(kind, set[i].0, side), pk.max(0.01), 0., 0.));
        }
        let panel = div()
            .w_full()
            .mt(px(8.))
            .py(px(52.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(marks)
            .child(hei(18., FontWeight::BOLD).mt(px(18.)).text_color(k.ink).child(title.to_owned()))
            .child(hei(13., FontWeight::MEDIUM).mt(px(6.)).text_color(k.mute).text_center().child(body.to_owned()));
        rise(panel, b.out(0.3, 0.9), 14.)
    }

    // -----------------------------------------------------------------------------------------
    // Saved albums and artists
    // -----------------------------------------------------------------------------------------

    fn lib_saved(&mut self, lx: &Lx, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let (b, probe) = seen("lib-seen-saved", &lx.mo, w, cx);
        let albums = self.sections.saved == Shelf::Albums;
        let busy = self.sections.saved_busy;

        // Shelf switch and refresh.
        let mut right = div().flex().items_center().gap(px(10.));
        for (shelf, title) in [(Shelf::Albums, "专辑"), (Shelf::Artists, "歌手")] {
            let on = self.sections.saved == shelf;
            let el = self.lib_chip(
                lx,
                &format!("ncm-saved-{shelf:?}"),
                title.into(),
                on,
                false,
                Box::new(move |s, _, cx| {
                    if s.sections.saved != shelf {
                        s.load_saved(shelf, cx)
                    }
                }),
                w,
                cx,
            );
            right = right.child(el);
        }
        let (rs, rhv) = hover("lib-hv-saved-refresh", &lx.mo, w, cx);
        let rhv = if busy { 0. } else { rhv };
        let angle = if busy && lx.mo.on {
            lx.mo.want.set(true);
            lx.mo.clock * TAU * 0.8
        } else {
            -0.5 + rhv * PI
        };
        let tab = self.sections.saved;
        let wash = lx.wash();
        let (refresh, _) = ctl("ncm-saved-refresh", !busy, w, cx);
        let mut refresh = refresh
            .role(Role::Button)
            .aria_label(if busy { "正在刷新" } else { "刷新" })
            .size(px(38.))
            .rounded_full()
            .bg(mix(k.field, wash, rhv))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .child(reload_mark(mix(k.soft, tn.accent, if busy { 1. } else { rhv }), 16., angle, 1.6));
        if !busy {
            refresh = refresh.cursor_pointer().on_hover(track_hover(&rs)).on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if !s.sections.saved_busy {
                    s.load_saved(tab, cx)
                }
            }));
        }
        right = right.child(div().w(px(1.)).h(px(20.)).mx(px(2.)).bg(k.hair)).child(waudit("ncm-saved-refresh", refresh));

        let total = self.sections.saved_rows.len();
        let aside = (!busy && self.sections.saved_error.is_empty() && total > 0).then(|| if albums { format!("{total} 张专辑") } else { format!("{total} 位歌手") });
        let head = Self::lib_heading(lx, &b, (3, tn.c), "我收藏的", aside, Some(right.into_any_element()));
        let mut body = div().w_full().flex().flex_col().mt(px(22.));

        if busy {
            body = body.child(self.lib_saved_ghost(lx, albums));
            return div().relative().w_full().child(probe).child(head).child(body).into_any_element();
        }
        if !self.sections.saved_error.is_empty() {
            let message = self.sections.saved_error.clone();
            body = body.child(hei(14., FontWeight::MEDIUM).text_color(k.soft).child(message));
            return div().relative().w_full().child(probe).child(head).child(body).into_any_element();
        }
        let release = self.sections.release.clone();
        let total_rows_raw = self.sections.saved_rows.len();
        let filtered_ix: Vec<usize> = self
            .sections
            .saved_rows
            .iter()
            .enumerate()
            .filter_map(|(i, c)| (!albums || release.is_empty() || classify(c) == release).then_some(i))
            .collect();
        if albums && total_rows_raw > 0 {
            let mut counts = BTreeMap::new();
            for album in &self.sections.saved_rows {
                *counts.entry(classify(album).to_owned()).or_insert(0usize) += 1
            }
            let rank = |k: &str| ["专辑", "EP", "Single", "EP/Single"].iter().position(|v| *v == k).unwrap_or(if k == "__unclassified__" { 5 } else { 4 });
            let mut options: Vec<(String, usize)> = counts.into_iter().collect();
            options.sort_by_key(|(k, _)| rank(k));
            options.insert(0, (String::new(), total_rows_raw));
            let mut chips = div().flex().flex_wrap().items_center().gap(px(8.));
            for (key, n) in options {
                let on = key == release;
                let filter = key.clone();
                let el = self.lib_chip(
                    lx,
                    &format!("ncm-release-{key}"),
                    format!("{}  {n}", class_label(&key)),
                    on,
                    false,
                    Box::new(move |s, _, cx| {
                        s.sections.release = filter.clone();
                        s.sections.saved_limit = 40;
                        cx.notify()
                    }),
                    w,
                    cx,
                );
                chips = chips.child(el);
            }
            let line = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(chips)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(figure(13., FontWeight::MEDIUM).text_color(k.soft).child(format!("{} / {}", filtered_ix.len(), total_rows_raw)))
                        .child(hei(12., FontWeight::MEDIUM).text_color(k.mute).child("张 · 按网易云标注")),
                );
            body = body.child(rise(line, b.out(0.1, 0.9), 10.));
        }
        if filtered_ix.is_empty() {
            let title = if total_rows_raw > 0 {
                "没有符合筛选条件的专辑"
            } else if albums {
                "暂无收藏专辑"
            } else {
                "暂无收藏歌手"
            };
            body = body.child(self.lib_empty(lx, &b, title, "在网易云音乐收藏后，刷新即可在这里看到。"));
            return div().relative().w_full().child(probe).child(head).child(body).into_any_element();
        }
        let limit = self.sections.saved_limit;
        let shown_len = filtered_ix.len().min(limit);
        let min = twilight_ui::nova::tile(if albums { 150. } else { 132. });
        let gap = 22.;
        let row_gap = 28.;
        let cols = (((lx.cw + gap) / (min + gap)).floor() as usize).clamp(2, 9);
        let side = ((lx.cw - gap * (cols - 1) as f32) / cols as f32).floor();
        let tile_h = if albums { side + 76. } else { side + 36. };
        let row_stride = tile_h + row_gap;
        let total_grid_rows = shown_len.div_ceil(cols);
        let saved_top_cell = w
            .use_keyed_state("lib-saved-grid-top", cx, |_, _| Rc::new(Cell::new(None::<f32>)))
            .read(cx)
            .clone();
        let (first_row, last_row) = grid_visible_rows(saved_top_cell.get(), lx.mo.vh, total_grid_rows, row_stride);
        let vh = lx.mo.vh;
        let top_probe = canvas(
            move |b, w, _| {
                let y = b.origin.y.as_f32();
                saved_top_cell.set(Some(y));
                let next = grid_visible_rows(Some(y), vh, total_grid_rows, row_stride);
                if next != (first_row, last_row) {
                    w.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_0();
        let mut grid = div().relative().w_full().mt(px(22.)).flex().flex_col().child(top_probe);
        if first_row > 0 {
            grid = grid.child(div().w_full().h(px(first_row as f32 * row_stride)).flex_shrink_0());
        }
        for r in first_row..last_row {
            let start = r * cols;
            let end = (start + cols).min(shown_len);
            let mut row_el = div()
                .w_full()
                .h(px(tile_h))
                .flex_shrink_0()
                .flex()
                .gap_x(px(gap));
            if r + 1 < total_grid_rows {
                row_el = row_el.mb(px(row_gap));
            }
            for (slot, &ix) in filtered_ix[start..end].iter().enumerate() {
                let i = start + slot;
                let kin = b.out(0.16 + (i.min(cols * 2)) as f32 * 0.04, 0.9);
                let v = self.sections.saved_rows[ix].clone();
                row_el = row_el.child(self.lib_saved_tile(lx, &v, albums, side, kin, w, cx));
            }
            grid = grid.child(row_el);
        }
        if last_row < total_grid_rows {
            let rem = total_grid_rows - last_row;
            let tail_h = rem as f32 * row_stride - row_gap;
            if tail_h > 0. {
                grid = grid.child(div().w_full().h(px(tail_h)).flex_shrink_0());
            }
        }
        body = body.child(grid);
        if filtered_ix.len() > limit {
            let el = self.lib_pill(
                lx,
                "ncm-saved-more",
                "显示更多".into(),
                Mark::None,
                Look::Soft,
                true,
                Box::new(|s, _, cx| {
                    s.sections.saved_limit += 40;
                    cx.notify()
                }),
                w,
                cx,
            );
            body = body.child(div().mt(px(30.)).w_full().flex().justify_center().child(el));
        }
        div().relative().w_full().child(probe).child(head).child(body).into_any_element()
    }

    fn lib_saved_ghost(&self, lx: &Lx, albums: bool) -> AnyElement {
        let k = lx.k;
        let gap = 22.;
        let cols = (((lx.cw + gap) / (twilight_ui::nova::tile(150.) + gap)).floor() as usize).clamp(2, 9);
        let side = ((lx.cw - gap * (cols - 1) as f32) / cols as f32).floor();
        let mut grid = div().w_full().flex().gap(px(gap)).on_children_prepainted(record("ncm-saved-loading"));
        for i in 0..cols {
            let pulse = if lx.mo.on {
                lx.mo.want.set(true);
                0.5 + 0.5 * (lx.mo.clock * 2.6 - i as f32 * 0.45).sin()
            } else {
                0.5
            };
            let block = mix(k.field, k.ink, if k.dark { 0.05 } else { 0.035 } * (0.6 + 0.4 * pulse));
            grid = grid.child(
                div()
                    .w(px(side))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(!albums, |d| d.items_center())
                    .child(div().size(px(side)).rounded(px(if albums { 14. } else { side / 2. })).bg(block))
                    .child(div().w(relative(0.6)).h(px(11.)).rounded_full().bg(block)),
            );
        }
        grid.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn lib_saved_tile(&mut self, lx: &Lx, v: &Value, albums: bool, side: f32, k_in: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let kind = if albums { "album" } else { "artist" };
        let id = format!("ncm-{kind}-{}", label(&v["id"]));
        let (hs, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
        let url = self.cover_url(v, &SAVED_KEYS, ArtworkSize::Grid);
        let name = string(v, "name");
        let radius = if albums { 14. } else { side / 2. };
        let hue = url.as_deref().and_then(|u| cover_hues(u, w, cx).ok()).and_then(|h| h.first().copied()).unwrap_or(lx.hues[2]);
        let plate = field_at(hue, if k.dark { 0.62 } else { 0.7 }, 0.1);
        let pic = div()
            .relative()
            .size(px(side))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(mix(k.field, plate, 0.5))
            .flex()
            .items_center()
            .justify_center()
            .child(hei(side * 0.28, FontWeight::BOLD).text_color(k.page).child(initial(&name)))
            .when_some(url, |d, u| d.child(img(twilight_ui::resolve_image_source(&u)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover)));
        let art = div()
            .relative()
            .size(px(side))
            .when(!albums, |d| d.child(div().absolute().inset(px(-6.)).rounded_full().border_2().border_color(plate.opacity(hv))))
            .when(albums, |d| d.child(div().absolute().inset_0().rounded(px(radius)).bg(plate).opacity(hv)))
            .child(posed(pic, if albums { 1. } else { 1. + 0.03 * hv }, if albums { -7. * hv } else { 0. }, if albums { -7. * hv } else { 0. }));
        let mut sub: Option<String> = None;
        if albums {
            let mut parts = Vec::new();
            if let Some(artist) = v["artist"].as_str().or_else(|| v["artists"][0]["name"].as_str()).filter(|s| !s.is_empty()) {
                parts.push(artist.to_owned());
            }
            if classify(v) != "__unclassified__" {
                parts.push(class_label(classify(v)).to_owned());
            }
            if v["isExplicit"] == true {
                parts.push("E".into());
            }
            if !parts.is_empty() {
                sub = Some(parts.join(" · "));
            }
        }
        let capture = v.clone();
        let (el, _) = ctl(id.clone(), true, w, cx);
        let el = el
            .role(Role::Button)
            .aria_label(name.clone())
            .w(px(side))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!albums, |d| d.items_center())
            .cursor_pointer()
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .on_hover(track_hover(&hs))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                let v = capture.clone();
                if albums {
                    s.remember_entity_origin();
                    s.section_songs(NcmSongs::Album, v, cx)
                } else {
                    s.stage(Stage::Artist, v, cx)
                }
            }))
            .child(art)
            .child(
                hei(14., FontWeight::MEDIUM)
                    .mt(px(12.))
                    .text_color(mix(k.ink, tn.accent, hv * 0.8))
                    .when(albums, |d| d.line_clamp(2))
                    .when(!albums, |d| d.truncate().text_center().max_w(px(side)))
                    .child(name),
            )
            .when_some(sub, |d, s| d.child(hei(12., FontWeight::MEDIUM).mt(px(3.)).text_color(k.mute).truncate().max_w(px(side)).child(s)));
        rise(audit(&id, el), k_in, 18.)
    }

    // -----------------------------------------------------------------------------------------
    // Listening sync
    // -----------------------------------------------------------------------------------------

    fn lib_sync(&mut self, lx: &Lx, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let tn = lx.tn;
        let Some(st) = self.rt.as_ref().map(|r| r.ncm_listening_sync_status()) else {
            return div().into_any_element();
        };
        let (b, probe) = seen("lib-seen-sync", &lx.mo, w, cx);
        let enabled = st.enabled;
        let failed = st.last_error.is_some();
        let status = if !st.available {
            "网易云音源未启用，或此设备暂不支持听歌同步。".to_owned()
        } else if !st.enabled {
            "已关闭".to_owned()
        } else if let Some(err) = &st.last_error {
            err.clone()
        } else if let Some(title) = &st.last_submitted_title {
            format!("最近已提交：{} · {} 秒", title, st.last_submitted_seconds.unwrap_or(0))
        } else {
            "已开启，登录后播放的歌曲会在切歌或结束时提交。".to_owned()
        };
        let on_k = glide("lib-sync-on", if enabled { 1. } else { 0. }, 0.38, &lx.mo, w, cx);
        let (hs, hv) = hover("lib-hv-sync", &lx.mo, w, cx);
        let turning = enabled && lx.playing && lx.mo.on && twilight_ui::nova::ambient();
        if turning {
            lx.mo.want.set(true);
        }
        let angle = if turning { lx.mo.clock * 1.4 } else { on_k * PI + hv * 0.6 };
        let mark_color = mix(k.mute, tn.accent, on_k);
        let mark = div()
            .size(px(52.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(k.page, tn.accent, (if k.dark { 0.16 } else { 0.1 }) * (0.4 + 0.6 * on_k)))
            .flex()
            .items_center()
            .justify_center()
            .child(sync_mark(mark_color, 24., angle));
        let status_color = if failed { hex(0xe5484d) } else if enabled { tn.accent } else { k.mute };
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(hei(16., FontWeight::BOLD).text_color(k.ink).child("同步听歌记录到网易云"))
            .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child("将开启后实际收听的歌曲和时长同步至当前网易云账号。本地歌曲需已关联网易云歌曲。"))
            .child(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(6.)).rounded_full().bg(status_color).flex_shrink_0())
                    .child(hei(12.5, FontWeight::MEDIUM).text_color(status_color).truncate().child(status)),
            );
        let track_w = 54.;
        let knob = 24.;
        let (el, _) = ctl("stream-ncm-listening-sync-toggle", true, w, cx);
        let switch = el
            .role(Role::Switch)
            .aria_toggled(if enabled { Toggled::True } else { Toggled::False })
            .aria_label(if enabled { "听歌同步：已开启" } else { "听歌同步：已关闭" })
            .relative()
            .w(px(track_w))
            .h(px(32.))
            .flex_shrink_0()
            .rounded_full()
            .cursor_pointer()
            .bg(mix(mix(k.field, k.ink, 0.1 + 0.05 * hv), tn.accent, on_k))
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .on_hover(track_hover(&hs))
            .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.toggle_ncm_listening_sync(cx)))
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4. + (track_w - knob - 8.) * on_k))
                    .size(px(knob))
                    .rounded_full()
                    .bg(mix(hex(0xffffff), tn.on_accent, on_k * 0.0))
                    .shadow(vec![BoxShadow {
                        color: hex(0x000000).opacity(0.18),
                        offset: point(px(0.), px(2.)),
                        blur_radius: px(6.),
                        spread_radius: px(0.),
                        inset: false,
                    }]),
            );
        let row = div()
            .w_full()
            .px(px(28.))
            .py(px(24.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(k.field)
            .flex()
            .items_center()
            .gap(px(20.))
            .child(mark)
            .child(words)
            .child(audit("ncm-listening-sync-toggle", switch));
        div().relative().w_full().child(probe).child(rise(row, b.out(0.0, 0.9), 14.)).into_any_element()
    }

    fn lib_footer(lx: &Lx) -> AnyElement {
        div()
            .mt(px(twilight_ui::nova::space(96.)))
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(dots_mark(lx.tn.accent, 22.))
            .child(hei(12., FontWeight::MEDIUM).line_height(px(18.)).text_color(lx.k.mute).child("暮光回响"))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Controls
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn lib_pill(&mut self, lx: &Lx, id: &str, label: String, mark: Mark, look: Look, enabled: bool, act: Act, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lx.f;
        let k = lx.k;
        let tn = lx.tn;
        let wash = lx.wash();
        let (state, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let (bg, fg) = match look {
            Look::FieldSolid => (f.pill, f.on_pill),
            Look::FieldGhost => (f.text.opacity(0.12 + 0.1 * hv), f.text),
            Look::Accent => (mix(tn.accent, hex(0x000000), 0.12 * hv), tn.on_accent),
            Look::Soft => (mix(k.field, wash, hv), mix(k.ink, tn.accent, hv)),
        };
        let icon: Option<AnyElement> = match mark {
            Mark::None => None,
            Mark::Play => Some(posed(play_pause_mark(fg, 13., 0.), 1., 2. * hv, 0.)),
            Mark::Heart => Some(posed(prime_icon("heart", px(15.), fg), 1. + 0.12 * hv, 0., 0.)),
            Mark::Download => Some(posed(prime_icon("download", px(14.), fg), 1., 0., 1.5 * hv)),
            Mark::Plus => Some(posed(plus_mark(fg, 13.), 1., 0., 0.)),
            Mark::Cloud => Some(prime_icon("cloud", px(15.), fg).into_any_element()),
        };
        let (el, _) = ctl(id.to_owned(), enabled, w, cx);
        let tall = matches!(look, Look::FieldSolid | Look::FieldGhost);
        let mut el = el
            .role(Role::Button)
            .aria_label(label.clone())
            .h(px(if tall { 46. } else { 42. }))
            .pl(px(if icon.is_some() { 18. } else { 22. }))
            .pr(px(22.))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(9.))
            .flex_shrink_0()
            .children(icon)
            .child(hei(if tall { 14.5 } else { 13.5 }, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child(label))
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)));
        if enabled {
            el = el.cursor_pointer().on_hover(track_hover(&state)).on_click(cx.listener(move |s, _: &ClickEvent, w, cx| act(s, w, cx)));
        } else {
            el = el.opacity(0.42);
        }
        waudit(id.to_owned(), posed(el, 1. + 0.035 * hv, 0., 0.)).into_any_element()
    }

    /// A small choice chip; `field` draws it on the stage's colour field.
    #[allow(clippy::too_many_arguments)]
    fn lib_chip(&mut self, lx: &Lx, id: &str, label: String, chosen: bool, field: bool, act: Act, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = lx.k;
        let f = lx.f;
        let tn = lx.tn;
        let wash = lx.wash();
        let (state, hv) = hover(format!("lib-hv-{id}"), &lx.mo, w, cx);
        let ck = glide(format!("lib-chip-{id}"), if chosen { 1. } else { 0. }, 0.32, &lx.mo, w, cx);
        let (bg, fg) = if field {
            (mix(f.text.opacity(0.1 + 0.08 * hv), f.text, ck), mix(f.text, f.bg, ck))
        } else {
            (mix(mix(k.field, wash, hv), tn.accent, ck), mix(mix(k.soft, k.ink, hv), tn.on_accent, ck))
        };
        let (el, _) = ctl(id.to_owned(), true, w, cx);
        let el = el
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_selected(chosen)
            .h(px(if field { 34. } else { 36. }))
            .px(px(16.))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .flex_shrink_0()
            .cursor_pointer()
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)))
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |s, _: &ClickEvent, w, cx| {
                cx.stop_propagation();
                act(s, w, cx)
            }))
            .child(hei(13., FontWeight::SEMIBOLD).line_height(px(18.)).text_color(fg).whitespace_nowrap().child(label));
        waudit(id.to_owned(), el).into_any_element()
    }
}
