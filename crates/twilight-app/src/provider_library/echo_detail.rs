//! Echo track list for the streaming library: the default preset's playlist, album, ranking
//! and liked-songs pages, in the language of the Echo homes.
//!
//! The page opens on a stage of the cover's own colour. The cover sits on the right in front of
//! a fan of flat plates, and the list's name, figures and actions sit on the left. Along the
//! bottom runs a tide: the playlist drawn as a landscape, one swell per song, its height the
//! song's length. While a song from this list plays, the part of the tide already heard lights
//! up, a marker rides its crest, the water moves and rings of sound roll off the cover. Below
//! sit a quiet search field, the sort tools and the songs themselves, drawn flat: no boxes,
//! a hairline under the heading, a soft wash under the pointer and the cover's colour on the
//! song that is playing, with its progress running along the row.
//!
//! Every interaction of the original list is kept: the same element ids, focus keys, keyboard
//! gestures, context menu, batch actions and audit records, so selection, locate and the probes
//! keep working. Only the drawing differs. Every word is a real label in the UI language.
//!
//! Motion is derived from time during render. Frames are only requested while something moves:
//! the entrance, the rows revealing themselves after a new search, a hover, the colour
//! crossfade, or the tide and progress while music from this list plays.

use super::view::audit;
use super::*;
use crate::streaming_components::{detail as stage, toolbar::Action};
use gpui::{
    Anchor, AnyElement, App, Bounds, BoxShadow, Canvas, ClickEvent, Div, FocusHandle, FontWeight, Hsla, MouseButton,
    ObjectFit, Pixels, Role, SharedString, Stateful, Window, anchored, canvas, deferred, div, img, point, relative,
};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Instant;
use twilight_pages::local_pages::echo_kit::*;
use twilight_theme::{BuiltInThemePresetId, ThemeIconSlot};
use twilight_ui::{
    ActiveThemeState, BohrPalette, CoverImg, ThemeIcon,
    icons::prime_icon,
    settings_text_input::{InlineInputOptions, SettingsTextInput},
};

#[path = "echo_recent.rs"]
mod recent;

/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.6;
/// Painted row height inside the list's row + 4px slot (64px stock); the look scales it.
fn row_h() -> f32 {
    twilight_ui::nova::row(60.)
}
/// Rows that take part in a staggered reveal; later rows are already in place.
const REVEAL_ROWS: usize = 24;
/// The stage's corner radius, which the tide and ripples keep inside.
pub(super) const RADIUS: f32 = 28.;
pub(super) const MAX_W: f32 = 1440.;
/// Gap between the title bar and the stage, matching the streaming home.
const TOP: f32 = 36.;
/// The column heading; the sticky heading appears once it scrolls away.
const HEAD_H: f32 = 46.;
/// Height of the tide band at the bottom of the stage.
const TIDE: f32 = 64.;
const TIDE_NARROW: f32 = 44.;
/// Swells in the tide; longer lists are sampled.
const LEVELS: usize = 72;
const SORTS: [(&str, &str); 5] = [
    ("default", "默认顺序"),
    ("title", "歌曲名称"),
    ("artist", "歌手"),
    ("album", "专辑"),
    ("duration", "时长"),
];

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

pub(super) fn string(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

pub(super) fn visual_frame() -> Option<f32> {
    std::env::var_os("TWILIGHT_GPUI_PROFILE")
        .is_some()
        .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS").ok())
        .flatten()
        .and_then(|v| v.trim().parse().ok())
}

pub(super) fn typed<E: Styled>(e: E, size: f32, weight: FontWeight) -> E {
    e.font_family(twilight_ui::nova::hei())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * twilight_ui::nova::leading(1.45)).round()))
}

/// The figure and unit for a duration, with the unit fixed by the final value so a count-up
/// never switches units halfway.
fn time_parts(total_min: f64, shown_min: f64) -> (String, &'static str) {
    if total_min >= 60. {
        let h = shown_min / 60.;
        let text = if total_min >= 6000. { grouped(h.round() as u64) } else { format!("{h:.1}") };
        (text, "小时")
    } else {
        (format!("{}", shown_min.round() as u64), "分钟")
    }
}

/// A play count in the units the final value calls for.
fn play_parts(total: f64, shown: f64) -> (String, &'static str) {
    if total >= 1e8 {
        (format!("{:.1}", shown / 1e8), "亿次播放")
    } else if total >= 1e5 {
        (format!("{}", (shown / 1e4).round() as u64), "万次播放")
    } else {
        (grouped(shown.round() as u64), "次播放")
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "rec" => "推荐",
        "album" => "专辑",
        "artist" => "歌手热门",
        "liked" => "收藏",
        "ranking" => "排行",
        _ => "歌单",
    }
}

fn kind_glyph(kind: &str) -> usize {
    match kind {
        "rec" | "ranking" => 1,
        "artist" => 2,
        "album" => 3,
        _ => 0,
    }
}

/// A rounded rectangle as a closed outline.
pub(super) fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Pts {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    let mut p = Vec::with_capacity(128);
    p.extend(arc_pts(x + w - r, y + r, r, -PI / 2., 0.));
    p.extend(arc_pts(x + w - r, y + h - r, r, 0., PI / 2.));
    p.extend(arc_pts(x + r, y + h - r, r, PI / 2., PI));
    p.extend(arc_pts(x + r, y + r, r, PI, PI * 1.5));
    p
}

/// The stage's bottom edge at `x`, following its rounded corners.
fn floor_y(x: f32, w: f32, h: f32, r: f32) -> f32 {
    let d = if x < r { r - x } else if x > w - r { x - (w - r) } else { 0. };
    if d <= 0. { h } else { h - r + (r * r - d.min(r).powi(2)).max(0.).sqrt() }
}

/// A smooth curve through `levels` (Catmull-Rom), sampled at `u` in 0..1.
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

/// A stable pseudo-random value in 0..1, for the swells of songs not loaded yet.
fn noise(seed: &str, i: usize) -> f32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in seed.bytes().chain(i.to_le_bytes()) {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// The playlist's landscape: one level per song (sampled for long lists), from song lengths.
fn tide_levels(d: &Detail, seed: &str) -> (Vec<f32>, bool) {
    let n = d.total;
    if n == 0 {
        return (Vec::new(), false);
    }
    let m = n.clamp(2, LEVELS);
    let picks: Vec<Option<f64>> = (0..m)
        .map(|j| {
            let i = if n <= m { j.min(n - 1) } else { j * n / m };
            d.row(i).and_then(|t| t["duration"].as_f64()).filter(|v| *v > 0.)
        })
        .collect();
    let known: Vec<f64> = picks.iter().flatten().copied().collect();
    let (lo, hi) = known.iter().fold((f64::MAX, 0_f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = (hi - lo).max(30.);
    let levels = picks
        .iter()
        .enumerate()
        .map(|(j, v)| match v {
            Some(v) => 0.3 + 0.7 * ((v - lo) / span) as f32,
            None => 0.32 + 0.42 * noise(seed, j),
        })
        .collect();
    (levels, !known.is_empty())
}

/// Records an element's bounds under its id and its window-scoped id, as the scoped controls do.
pub(super) fn waudit(id: impl Into<String>, inner: impl IntoElement) -> Div {
    let id = id.into();
    div()
        .on_children_prepainted(move |b, w, cx| {
            twilight_ui::audit::record(format!("window:{:?}:{id}", w.window_handle().window_id()), b.clone(), cx);
            twilight_ui::audit::record(id.clone(), b, cx);
        })
        .child(inner)
}

/// A focusable control with the scoped controls' focus key, so focus survives a switch of
/// presets and the probes find it in tab order.
pub(super) fn ctl(id: impl Into<SharedString>, enabled: bool, w: &mut Window, cx: &mut App) -> (Stateful<Div>, FocusHandle) {
    let id: SharedString = id.into();
    let focus = w
        .use_keyed_state(SharedString::from(format!("streaming-focus-{id}")), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let el = div().id(id).track_focus(&focus.clone().tab_stop(enabled)).tab_stop(enabled).aria_disabled(!enabled);
    (el, focus)
}

pub(super) fn search_mark(color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let r = side * 0.31;
            let c = (side * 0.43, side * 0.43);
            stroke_line(w, o, &circle_pts(c.0, c.1, r, 48), true, 1.6, color);
            let a = (c.0 + r * 0.74, c.1 + r * 0.74);
            stroke_line(w, o, &[a, (side * 0.88, side * 0.88)], false, 1.7, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

pub(super) fn cross_mark(color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (a, z) = (side * 0.22, side * 0.78);
            stroke_line(w, o, &[(a, a), (z, z)], false, 1.5, color);
            stroke_line(w, o, &[(z, a), (a, z)], false, 1.5, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Three bars whose lengths turn over as the order flips from ascending to descending.
pub(super) fn order_mark(color: Hsla, side: f32, desc: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let up = [0.36, 0.64, 0.92];
            for (i, y) in [0.24_f32, 0.5, 0.76].into_iter().enumerate() {
                let len = up[i] + (up[2 - i] - up[i]) * desc;
                stroke_line(w, o, &[(side * 0.08, side * y), (side * (0.08 + len * 0.84), side * y)], false, 1.8, color);
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

// ---------------------------------------------------------------------------------------------
// Frame state
// ---------------------------------------------------------------------------------------------

/// Page colours from the theme.
#[derive(Clone, Copy)]
pub(super) struct Kit {
    pub(super) dark: bool,
    pub(super) page: Hsla,
    pub(super) ink: Hsla,
    pub(super) mute: Hsla,
    pub(super) soft: Hsla,
    pub(super) hair: Hsla,
    pub(super) field: Hsla,
    pub(super) lift: Hsla,
    pub(super) fallback: [f32; 3],
}

impl Kit {
    pub(super) fn new(w: &Window, cx: &App) -> Self {
        let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
        let dark = theme.palette.is_dark;
        let page = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..theme.palette.fg };
        Self {
            dark,
            page,
            ink,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            soft: mix(ink, page, twilight_ui::nova::mute(0.2)),
            hair: ink.opacity(twilight_ui::nova::hair(if dark { 0.12 } else { 0.1 })),
            field: mix(page, ink, if dark { 0.06 } else { 0.04 }),
            lift: if dark { mix(page, ink, 0.08) } else { mix(page, hex(0xffffff), 0.8) },
            fallback: to_lab(Hsla { a: 1., ..twilight_ui::nova::fixed_accent(dark).unwrap_or(theme.palette.primary) }),
        }
    }
}

/// Interpolated playback position, so the progress line moves every frame between ticks.
struct Clock {
    id: String,
    pos: f64,
    at: Instant,
    playing: bool,
}

/// A value easing towards a target.
struct Ease {
    from: f32,
    to: f32,
    at: Instant,
}

fn ease(slot: &mut Option<Ease>, target: f32, dur: f32, on: bool, want: &Cell<bool>) -> f32 {
    let e = slot.get_or_insert_with(|| Ease { from: target, to: target, at: Instant::now() });
    let sample = |e: &Ease| e.from + (e.to - e.from) * cubic_io(e.at.elapsed().as_secs_f32() / dur);
    if (target - e.to).abs() > 1e-4 {
        e.from = sample(e);
        e.to = target;
        e.at = Instant::now();
    }
    if !on {
        return e.to;
    }
    if e.at.elapsed().as_secs_f32() < dur && e.from != e.to {
        want.set(true);
    }
    sample(e)
}

/// Which columns fit.
#[derive(Clone, Copy)]
struct Cols {
    album: bool,
    narrow: bool,
    hearts: bool,
}

/// Echo state kept on the library between frames. Everything the list's callbacks share lives
/// here rather than in keyed element state, because the header and rows render inside the
/// virtual list while the frame is prepared by the page itself.
#[derive(Default)]
pub(super) struct Slot {
    pub(super) frame: Option<Rc<Frame>>,
    born: Option<Instant>,
    enter: Option<(String, Instant)>,
    run: Option<(String, Instant, f32)>,
    tone: Option<ToneFade>,
    clock: Option<Clock>,
    pause: Option<Ease>,
    watch: Option<gpui::Subscription>,
    seen: (Option<String>, bool),
    pub(super) host_w: Rc<Cell<f32>>,
    /// The history dial's dots and the dot or row the pointer is on.
    dial: Rc<recent::DialHit>,
}

/// Everything the header and rows need for one frame.
pub(super) struct Frame {
    k: Kit,
    tn: Tone,
    f: Field,
    on: bool,
    enter: f32,
    clock: f32,
    vh: f32,
    list_t: f32,
    list_delay: f32,
    playing: bool,
    pause_k: f32,
    progress: f32,
    current_row: Option<usize>,
    side: f32,
    cw: f32,
    cols: Cols,
    palette: BohrPalette,
    kind: &'static str,
    cover: Option<String>,
    levels: Rc<Vec<f32>>,
    real_levels: bool,
}

impl Frame {
    pub(super) fn page(&self) -> Hsla {
        self.k.page
    }
    fn mo(&self, enter: f32) -> Mo {
        Mo { on: self.on, enter, clock: self.clock, vh: self.vh, want: Rc::new(Cell::new(false)) }
    }
    fn wash(&self) -> Hsla {
        mix(self.k.page, self.tn.accent, if self.k.dark { 0.18 } else { 0.11 })
    }
    fn list_playing(&self) -> bool {
        self.current_row.is_some() && self.playing
    }
}

/// What the stage canvas paints: the plates, the ripples and the tide.
#[derive(Clone, Copy)]
struct StagePaint {
    wide: bool,
    cover_x: f32,
    s: f32,
    tide: f32,
    plates: [Hsla; 3],
    plate_k: [f32; 3],
    spread: f32,
    sway: f32,
    ring: Hsla,
    ripple: f32,
    back: Hsla,
    front: Hsla,
    played: Hsla,
    clock: f32,
    grow_t: f32,
    flow: f32,
    loading: bool,
    mark: Option<f32>,
}

fn paint_stage(w: &mut Window, b: Bounds<Pixels>, sp: &StagePaint, levels: &[f32]) {
    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
    if sp.wide {
        let s = sp.s;
        let cy = (bh - sp.tide * 0.5) / 2.;
        let x0 = sp.cover_x;
        // Rings of sound rolling off the cover while this list plays.
        if sp.ripple > 0.01 {
            for i in 0..3 {
                let ph = (sp.clock * 0.3 + i as f32 / 3.).fract();
                let g = 4. + ph * 30.;
                let a = (1. - ph).powf(1.5) * 0.42 * sp.ripple;
                stroke_line(w, o, &rrect(x0 - g, cy - s / 2. - g, s + 2. * g, s + 2. * g, 18. + g), true, 1.4, sp.ring.opacity(a));
            }
        }
        // The fan of plates behind the cover, farthest first.
        for k in (0..3).rev() {
            let kk = (k + 1) as f32;
            let pk = sp.plate_k[k];
            if pk < 0.01 {
                continue;
            }
            let size = s * (1. - 0.1 * kk) * (0.85 + 0.15 * pk);
            let sway = 1. + 0.06 * (sp.clock * 2.4 - 0.7 * kk).sin() * sp.sway;
            let right = x0 + s + kk * 0.1 * s * sp.spread * pk * sway;
            let pcy = cy - kk * 0.03 * s;
            fill_polys(w, o, &[rrect(right - size, pcy - size / 2., size, size, 16. * size / s)], sp.plates[k].opacity(pk.min(1.)));
        }
    }
    if levels.is_empty() && !sp.loading {
        return;
    }
    // The tide: a back swell at full height, a front swell under it and the heard part lit.
    let level = |u: f32, layer: f32| -> f32 {
        let base = if sp.loading || levels.is_empty() {
            0.45 + 0.22 * (u * TAU * 1.4 - sp.clock * 2.2 + layer * 1.3).sin()
        } else {
            curve(levels, u)
        };
        let flow = sp.flow * 0.09 * (u * TAU * 2.6 - sp.clock * (1.3 + layer * 0.5) + layer * 1.7).sin();
        let grow = expo(((sp.grow_t - 0.35 - u * 0.55) / 0.9).clamp(0., 1.));
        ((base + flow) * grow).clamp(0., 1.1)
    };
    let top = |x: f32, amp: f32, layer: f32| floor_y(x, bw, bh, RADIUS) - amp * level(x / bw.max(1.), layer);
    let poly = |x1: f32, amp: f32, layer: f32| -> Pts {
        let n = ((x1 / 4.).ceil() as usize).max(1);
        let mut pts = Vec::with_capacity(2 * n + 2);
        for j in 0..=n {
            let x = x1 * j as f32 / n as f32;
            pts.push((x, top(x, amp, layer)));
        }
        for j in (0..=n).rev() {
            let x = x1 * j as f32 / n as f32;
            pts.push((x, floor_y(x, bw, bh, RADIUS) + 0.5));
        }
        pts
    };
    fill_polys(w, o, &[poly(bw, sp.tide, 0.)], sp.back);
    let front_amp = sp.tide * 0.62;
    fill_polys(w, o, &[poly(bw, front_amp, 1.)], sp.front);
    if let Some(m) = sp.mark {
        let xp = (m.clamp(0., 1.) * bw).max(0.5);
        fill_polys(w, o, &[poly(xp, front_amp, 1.)], sp.played);
        let yp = top(xp, front_amp, 1.);
        let ph = (sp.clock * 0.8).fract();
        if sp.flow > 0.01 {
            dot(w, o, (xp, yp), 5. + ph * 12., sp.played.opacity((1. - ph) * 0.35 * sp.flow));
        }
        dot(w, o, (xp, yp), 5.5, sp.played);
    }
}

impl Library {
    /// Whether the detail draws as the Echo list: the default preset, outside workshop themes,
    /// for plain (ungrouped) track lists, unless `TWILIGHT_GPUI_LEGACY_SONG_LISTS` asks for the
    /// old list.
    pub(super) fn echo_list_on(&self, cx: &App) -> bool {
        let Some(d) = &self.detail else { return false };
        if d.parts.enabled {
            return false;
        }
        self.echo_theme_on(cx)
    }

    /// Whether the library draws in the Echo language at all: the default preset, outside
    /// workshop themes, unless `TWILIGHT_GPUI_LEGACY_SONG_LISTS` asks for the old pages.
    pub(super) fn echo_theme_on(&self, cx: &App) -> bool {
        if std::env::var_os("TWILIGHT_GPUI_LEGACY_SONG_LISTS").is_some() || twilight_ui::classic_frontend(cx) {
            return false;
        }
        if cx.try_global::<ActiveThemeState>().is_some_and(|t| t.workshop_runtime.is_some()) {
            return false;
        }
        self.shell
            .as_ref()
            .and_then(|s| s.upgrade())
            .is_some_and(|s| s.read(cx).model.preset_id == BuiltInThemePresetId::TwilightEchoDefault)
    }

    /// Prepares the frame the header and rows draw from, once per render of the page.
    pub(super) fn echo_prepare(&mut self, on: bool, gutter: f32, w: &mut Window, cx: &mut Context<Self>) {
        if !on || self.detail.is_none() {
            self.echo.frame = None;
            self.echo.enter = None;
            self.echo.run = None;
            self.echo.watch = None;
            return;
        }
        let shell = self.shell.as_ref().and_then(|s| s.upgrade());
        if self.echo.watch.is_none()
            && let Some(shell) = &shell
        {
            // The shell carries the transport; repaint when the song or its state changes.
            self.echo.watch = Some(cx.observe(shell, |this, shell, cx| {
                let pb = &shell.read(cx).model.playback;
                let seen = (pb.track_id.clone(), pb.is_playing);
                if this.echo.seen != seen {
                    this.echo.seen = seen;
                    if this.echo.frame.is_some() {
                        cx.notify();
                    }
                }
            }));
        }
        let (policy, track_id, is_playing, reported, duration) = shell
            .as_ref()
            .map(|s| {
                let m = &s.read(cx).model;
                (m.bar_motion_ms, m.playback.track_id.clone(), m.playback.is_playing, m.playback.position_sec, m.playback.duration_sec)
            })
            .unwrap_or((280, None, false, 0., 0.));
        let frame_at = visual_frame();
        let motion = policy > 120 && !cx.reduce_motion() && frame_at.is_none();
        let k = Kit::new(w, cx);
        let kind = self.css_detail_kind();
        let want = Cell::new(false);
        let now = Instant::now();

        let d = self.detail.as_ref().unwrap();
        let card_id = d.card["id"].to_string();
        let enter_key = format!("{kind}:{card_id}");
        let run_key = format!("{card_id}|{}|{}|{}|{}", d.query, d.sort, d.desc, d.total > 0);
        let cover_src = match kind {
            "ranking" => d.row(0).cloned(),
            "recent" => recent::latest_row(d),
            _ => Some(d.card.clone()),
        };
        // While the history reloads it has no rows; hold its colours until the new ones arrive.
        let hold_tone = kind == "recent" && d.total == 0 && (self.busy || !d.pending.is_empty());
        let current_row = self
            .current
            .as_ref()
            .and_then(|(id, _)| d.pages.iter().find_map(|(start, rows)| rows.iter().position(|r| string(r, "id") == *id).map(|j| start + j)));
        let (levels, real_levels) = tide_levels(d, &card_id);
        let cover = cover_src.as_ref().and_then(|v| self.css_cover(v, twilight_core::ArtworkSize::Grid)).filter(|s| !s.trim().is_empty());
        let cols = Cols { album: false, narrow: false, hearts: self.shows_track_hearts() };

        // Entrance and the listing's reveal.
        let born = *self.echo.born.get_or_insert(now);
        if self.echo.enter.as_ref().is_none_or(|(key, _)| *key != enter_key) {
            self.echo.enter = Some((enter_key, now));
            self.echo.run = None;
            if let Some(t) = &mut self.echo.tone {
                t.key = None;
            }
        }
        let pace = twilight_ui::nova::pace();
        let entering = motion && twilight_ui::nova::entrance();
        let enter = if entering { self.echo.enter.as_ref().map_or(100., |(_, at)| at.elapsed().as_secs_f32() * pace) } else { 100. };
        let clock = frame_at.unwrap_or_else(|| born.elapsed().as_secs_f32() * pace);
        if motion && enter < ENTER_END {
            want.set(true);
        }
        let (list_t, list_delay) = match &mut self.echo.run {
            Some((key, at, delay)) if *key == run_key => (at.elapsed().as_secs_f32(), *delay),
            slot => {
                let delay = (0.45 - enter).max(0.);
                *slot = Some((run_key, now, delay));
                (0., delay)
            }
        };
        let list_t = if entering { list_t * pace } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            want.set(true);
        }

        // Colour: the cover's hues, crossfading when the cover changes.
        let fallback = k.fallback;
        let plain = hue_set(&[], fallback);
        let target = match &cover {
            _ if hold_tone => None,
            Some(url) => cover_hues(url, w, cx).ok().map(|hues| (url.clone(), hue_set(&hues, fallback))),
            None => Some((String::new(), plain)),
        };
        let fresh = enter < 0.08;
        let ts = self.echo.tone.get_or_insert_with(|| ToneFade { key: None, from: plain, to: plain, at: now });
        let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
        if let Some((key, base)) = target
            && ts.key.as_deref() != Some(key.as_str())
        {
            ts.from = if motion && !(ts.key.is_none() && fresh) { sample(ts) } else { base };
            ts.to = base;
            ts.key = Some(key);
            ts.at = now;
        }
        let hues = if motion { sample(ts) } else { ts.to };
        if motion && ts.at.elapsed().as_secs_f32() < TONE_SECS && ts.from != ts.to {
            want.set(true);
        }
        let tn = tone(hues, k.page, k.dark);
        let f = color_field(hues, k.dark);

        // Playback.
        let tid = track_id.unwrap_or_default();
        let pos = if motion {
            let c = self.echo.clock.get_or_insert_with(|| Clock { id: String::new(), pos: reported, at: now, playing: is_playing });
            let predicted = c.pos + if c.playing { c.at.elapsed().as_secs_f64() } else { 0. };
            if c.id != tid || c.playing != is_playing || (predicted - reported).abs() > 0.9 {
                c.id = tid;
                c.pos = reported;
                c.at = now;
                c.playing = is_playing;
                reported
            } else if duration > 0. {
                predicted.min(duration)
            } else {
                predicted
            }
        } else {
            reported
        };
        let progress = if duration > 0. { (pos / duration).clamp(0., 1.) as f32 } else { 0. };
        let pause_k = ease(&mut self.echo.pause, if is_playing { 1. } else { 0. }, 0.36, motion, &want);

        // Geometry: the page's own margins, up to 1440 wide.
        let vw = w.viewport_size().width.as_f32();
        let measured = self.echo.host_w.get();
        let host = if measured > 1. { measured } else { (vw - 280.).max(320.) } - gutter;
        let side = twilight_ui::nova::margin((host * 0.042).clamp(24., 64.));
        let cw = (host.min(twilight_ui::nova::column(MAX_W)) - 2. * side).max(280.);
        let cols = Cols { album: cw >= 720., narrow: cw < 600., ..cols };
        let palette = cx.global::<ActiveThemeState>().palette.clone();

        self.echo.frame = Some(Rc::new(Frame {
            k,
            tn,
            f,
            on: motion,
            enter,
            clock,
            vh: w.viewport_size().height.as_f32(),
            list_t,
            list_delay,
            playing: is_playing,
            pause_k,
            progress,
            current_row,
            side,
            cw,
            cols,
            palette,
            kind,
            cover,
            levels: Rc::new(levels),
            real_levels,
        }));
        if motion && want.get() && w.is_window_active() {
            w.request_animation_frame();
        }
    }

    /// Colours for the floating back-to-top and locate buttons over the Echo list.
    pub(super) fn echo_float_colors(&self) -> Option<(Hsla, Hsla, Hsla, Hsla, &'static str)> {
        let fr = self.echo.frame.as_ref()?;
        let k = fr.k;
        let shadow = if k.dark { "0 12px 30px rgba(0,0,0,0.42)" } else { "0 10px 26px rgba(15,23,42,0.12)" };
        Some((k.lift, mix(k.lift, fr.tn.accent, if k.dark { 0.2 } else { 0.12 }), k.hair, fr.tn.accent, shadow))
    }

    fn echo_act(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        match action {
            Action::Query(q) => self.reorder(q, d.sort, d.desc, cx),
            Action::Sort(sort) => self.reorder(d.query.clone(), sort, d.desc, cx),
            Action::Direction => self.reorder(d.query.clone(), d.sort, !d.desc, cx),
            Action::Refresh => self.open_with(d.card.clone(), true, cx),
        }
    }

    /// Pauses or resumes the transport through the shell, as the player bar does.
    fn echo_toggle(&self, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell.as_ref().and_then(|s| s.upgrade()) {
            shell.read(cx).dispatch_action(&twilight_shell::view_model::ShellAction::TogglePlayPause);
        }
    }

    /// Centres page content in the 1440 column with the page's side margins.
    fn echo_column(fr: &Frame, inner: impl IntoElement) -> Div {
        div().w_full().flex().justify_center().child(div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).px(px(fr.side)).child(inner))
    }

    // -----------------------------------------------------------------------------------------
    // Header: stage, toolbar, selection and column heading
    // -----------------------------------------------------------------------------------------

    pub(super) fn echo_header(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fr) = self.echo.frame.clone() else {
            return div().into_any_element();
        };
        let mo = fr.mo(fr.enter);
        let stage = self.echo_stage(&fr, &mo, w, cx);
        let collection = self.sections.artist_collection();
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .pt(px(twilight_ui::nova::space(TOP)))
            .font_family(twilight_ui::nova::hei())
            .text_color(fr.k.ink)
            .child(stage);
        if !collection {
            let toolbar = self.echo_toolbar(&fr, &mo, w, cx);
            col = col.child(div().mt(px(twilight_ui::nova::space(26.))).child(audit("stream-filter", toolbar)));
        }
        if let Some(extra) = self.section_header(&fr.palette, cx) {
            col = col.child(div().mt(px(twilight_ui::nova::space(18.))).child(extra));
        }
        if collection {
            col = col.pb(px(110.)).child(
                div().mt(px(twilight_ui::nova::space(22.)))
                    .child(self.section_collection(&fr.palette, fr.cw, cx)),
            );
            if fr.on && mo.want.get() && w.is_window_active() {
                w.request_animation_frame();
            }
            return Self::echo_column(&fr, col).into_any_element();
        }
        if !self.error.is_empty() {
            col = col.child(div().mt(px(twilight_ui::nova::space(16.))).child(self.failure(&fr.palette, cx)));
        }
        let (total, loading, selecting) = self
            .detail
            .as_ref()
            .map_or((0, false, false), |d| (d.total, self.busy || !d.pending.is_empty(), d.selection.len() > 0 || d.selection.managing));
        if total == 0 {
            col = col.child(if loading { self.echo_skeleton(&fr, &mo) } else { self.echo_empty(&fr, &mo, w, cx) });
        } else {
            if selecting {
                col = col.child(div().mt(px(twilight_ui::nova::space(18.))).child(self.echo_selection(&fr, &mo, w, cx)));
            }
            let b = mo.beat(Some(mo.enter));
            col = col.child(rise(div().mt(px(twilight_ui::nova::space(if selecting { 10. } else { 18. }))).child(self.echo_heading(&fr)), b.out(0.4, 0.8), 10.));
        }
        if fr.on && mo.want.get() && w.is_window_active() {
            w.request_animation_frame();
        }
        Self::echo_column(&fr, col).into_any_element()
    }

    /// The column heading, also drawn as the sticky heading once the header scrolls away.
    fn echo_heading(&self, fr: &Frame) -> AnyElement {
        let k = fr.k;
        let label = |text: &'static str| hei(12., FontWeight::MEDIUM).text_color(k.mute).whitespace_nowrap().child(text);
        let index_w = if fr.cols.narrow { 44. } else { 56. };
        div()
            .w_full()
            .h(px(HEAD_H))
            .flex()
            .items_center()
            .bg(k.page)
            .border_b_1()
            .border_color(k.hair)
            .child(div().w(px(index_w)).flex_shrink_0().flex().justify_center().child(label("#")))
            .child(div().w(px(58.)).flex_shrink_0().child(label("标题")))
            .child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().flex_shrink(1.))
            .when(fr.cols.album, |d| d.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().child(label("专辑"))))
            .when(fr.cols.hearts, |d| d.child(div().w(px(44.)).flex_shrink_0()))
            .child(div().w(px(76.)).pr(px(22.)).flex_shrink_0().flex().justify_end().child(label("时长")))
            .into_any_element()
    }

    /// The heading pinned over the list once the header has scrolled away.
    pub(super) fn echo_sticky(&self, gutter: f32) -> Option<AnyElement> {
        let fr = self.echo.frame.clone()?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(px(gutter))
                .bg(fr.k.page)
                .flex()
                .justify_center()
                .child(div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).px(px(fr.side)).occlude().child(audit("stream-sticky-heading", self.echo_heading(&fr))))
                .into_any_element(),
        )
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

    fn echo_stage(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let f = fr.f;
        let b = mo.beat(Some(mo.enter));
        let kind = fr.kind;
        let card = d.card.clone();
        let count = if d.scope.is_some() { d.count } else { card["trackCount"].as_u64().unwrap_or(0) as usize };
        let external = d
            .scope
            .as_ref()
            .map(|lease| lease.scope.provider.as_str())
            .or_else(|| self.external.as_ref().and_then(|s| s.active()).map(|p| p.id.as_str()))
            .or_else(|| self.home.as_ref().and_then(|h| h.active.as_ref()).map(|p| p.id.as_str()))
            .is_some_and(|id| id != "ncm" && id != "local");
        let unit = if external && matches!(kind, "playlist" | "rec") { "项" } else { "首歌曲" };
        let minutes = d.duration / 60.;
        let plays = card["playCount"].as_f64().unwrap_or(0.);
        let total = d.total;
        let disabled = self.busy || total == 0;
        let loading = total == 0 && (self.busy || !d.pending.is_empty());
        let title = {
            let t = string(&card, "name");
            if t.trim().is_empty() { kind_label(kind).to_owned() } else { t }
        };
        let creator = [string(&card, "creatorName"), string(&card["creator"], "nickname"), string(&card, "artist")]
            .into_iter()
            .find(|s| !s.trim().is_empty());
        let desc = if matches!(kind, "liked" | "ranking") {
            String::new()
        } else {
            let s = string(&card, "description");
            let s = if s.trim().is_empty() { string(&card, "intro") } else { s };
            s.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let heart_mode = matches!(self.sections.songs, Some(twilight_core::NcmSongs::Liked(_))) && self.active_supports("fetchIntelligenceList");
        let managing=d.selection.managing;
        let downloads = self.rt.as_ref().map(|r| r.downloads().counts().0).unwrap_or(0);
        let show_downloads = self.active_supports("createDownload") || downloads > 0;
        let cw = fr.cw;
        let wide = cw >= 760.;
        let list_playing = fr.list_playing();

        // Actions, with the original ids and behaviour.
        let mut pills = div().flex().flex_wrap().items_center().gap(px(10.));
        let mut n = 0usize;
        let add = |el: AnyElement, n: &mut usize| {
            let k = b.out(0.42 + *n as f32 * 0.05, 0.9);
            *n += 1;
            rise(div().child(el), k, 12.)
        };
        let play = self.echo_pill("stream-play-all", "播放全部".into(), 0, true, !disabled, fr, mo, |s, _, cx| s.play_all(cx), w, cx);
        pills = pills.child(add(play, &mut n));
        let shuffle = self.echo_pill(
            "stream-shuffle",
            "随机".into(),
            1,
            false,
            !disabled,
            fr,
            mo,
            |s, _, cx| s.play_collection(true, cx),
            w,
            cx,
        );
        pills = pills.child(add(shuffle, &mut n));
        let el=self.echo_pill("stream-batch-actions",if managing{"退出批量".into()}else{"批量管理".into()},2,false,!disabled,fr,mo,|s,_,cx|s.manage(cx),w,cx);
        pills=pills.child(add(el,&mut n));
        if heart_mode {
            let el = self.echo_pill("stream-heart-mode", "心动模式".into(), 2, false, !disabled, fr, mo, |s, _, cx| s.start_heart_mode(None, cx), w, cx);
            pills = pills.child(add(el, &mut n));
        }
        if show_downloads {
            let label = if downloads == 0 { "下载".to_owned() } else { format!("下载 ({downloads})") };
            let el = self.echo_pill("stream-detail-downloads", label, 3, false, true, fr, mo, |s, _, cx| s.toggle_downloads(cx), w, cx);
            pills = pills.child(add(el, &mut n));
        }

        // Figures, counting up on entrance.
        let marks = [f.pill, f.ink, f.ink2];
        let mut figures = div().flex().flex_wrap().items_end().gap_x(px(30.)).gap_y(px(10.));
        let mut items: Vec<(String, &'static str)> = Vec::new();
        let kf = |i: usize| b.out(0.22 + i as f32 * 0.07, 1.5) as f64;
        items.push((grouped((count as f64 * kf(0)).round() as u64), if unit == "项" { "项" } else { "首歌曲" }));
        if minutes >= 1. {
            items.push(time_parts(minutes, minutes * kf(items.len())));
        }
        if plays > 0. {
            items.push(play_parts(plays, plays * kf(items.len())));
        }
        for (i, (value, unit)) in items.into_iter().enumerate() {
            let gk = back(b.lin(0.24 + i as f32 * 0.07, 0.6));
            let cell = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(glyph(i, marks[i % 3], 9.), gk.max(0.01), 0., 0.))
                .child(figure(twilight_ui::nova::title(22.), FontWeight::SEMIBOLD).text_color(f.text).child(value))
                .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).child(unit));
            figures = figures.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }

        // Words.
        let kicker = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .min_w_0()
            .child(glyph(kind_glyph(kind), f.pill, 10.))
            .child(hei(13., FontWeight::SEMIBOLD).text_color(f.soft).whitespace_nowrap().child(kind_label(kind)))
            .when_some(creator, |d, c| {
                d.child(div().w(px(3.)).h(px(3.)).rounded_full().bg(f.soft).flex_shrink_0())
                    .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).min_w_0().truncate().child(c))
            });
        let pad = if wide { 40. } else { 28. };
        let s = twilight_ui::nova::tile((cw * 0.2).clamp(196., 248.));
        let fan = 0.3 * s;
        let cover_x = cw - pad - s - fan;
        let words_w = if wide { cover_x - pad - 36. } else { cw - 2. * pad - 120. };
        let ts = headline_size(&title, words_w, if wide { &[44., 40., 36., 32., 28.] } else { &[30., 27., 24., 22.] });
        let headline = hei(ts, FontWeight::BOLD).line_height(px((ts * twilight_ui::nova::leading(1.22)).round())).text_color(f.text).line_clamp(2).child(title.clone());
        let about = (!desc.is_empty()).then(|| hei(14., FontWeight::MEDIUM).text_color(f.soft).line_clamp(2).max_w(px(640.)).child(desc));

        // The cover: a button that plays the list, or pauses and resumes it while it plays.
        let (cv_state, cv) = hover("sd-echo-hv-cover", mo, w, cx);
        let cs = if wide { s } else { twilight_ui::nova::tile(104.) };
        let cr = if wide { 18. } else { 14. };
        let cover_img = match &fr.cover {
            Some(url) => img(twilight_ui::resolve_image_source(url))
                .size_full()
                .rounded(px(cr))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .rounded(px(cr))
                .bg(mix(f.bg, f.ink, 0.3))
                .flex()
                .items_center()
                .justify_center()
                .child(hei(cs * 0.36, FontWeight::BOLD).line_height(px(cs * 0.4)).text_color(f.text).child(initial(&title)))
                .into_any_element(),
        };
        let pk = if fr.current_row.is_some() { fr.pause_k } else { 0. };
        let disc = (cs * 0.3).clamp(40., 64.);
        let cover_label = if fr.current_row.is_some() { if fr.playing { "暂停" } else { "继续播放" } } else { "播放全部" };
        let has_row = fr.current_row.is_some();
        let mut cover = div()
            .id("stream-echo-cover")
            .role(Role::Button)
            .aria_label(cover_label)
            .relative()
            .size(px(cs))
            .flex_shrink_0()
            .rounded(px(cr))
            .cursor_pointer()
            .on_hover(track_hover(&cv_state))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if has_row {
                    s.echo_toggle(cx);
                } else if s.detail.as_ref().is_some_and(|d| d.total > 0) && !s.busy {
                    s.play_all(cx);
                }
            }))
            .child(cover_img)
            .child(div().absolute().inset_0().rounded(px(cr)).bg(hex(0x000000).opacity(0.25 * cv)))
            .child(
                div().absolute().inset_0().flex().items_center().justify_center().child(posed(
                    div()
                        .size(px(disc))
                        .rounded_full()
                        .bg(f.pill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(cv)
                        .child(posed(play_pause_mark(f.on_pill, disc * 0.3, pk), 1., if pk > 0.5 { 0. } else { disc * 0.03 }, 0.)),
                    0.7 + 0.3 * cv,
                    0.,
                    0.,
                )),
            );
        if has_row && wide {
            let badge = div()
                .absolute()
                .left(px(12.))
                .bottom(px(12.))
                .h(px(28.))
                .px(px(11.))
                .rounded_full()
                .bg(f.pill)
                .flex()
                .items_center()
                .child(hei(12., FontWeight::SEMIBOLD).line_height(px(16.)).text_color(f.on_pill).child(if fr.playing { "正在播放" } else { "已暂停" }));
            cover = cover.child(badge);
        }
        let ck = b.out(0.08, 0.9);
        let cover = div()
            .on_children_prepainted(record("stream-echo-cover"))
            .child(posed(cover.opacity(b.out(0.06, 0.5)), (0.92 + 0.08 * ck) * (1. + 0.02 * cv), 0., 0.));

        // The canvas under everything.
        let tide = if wide { TIDE } else { TIDE_NARROW };
        let plate_k: [f32; 3] = std::array::from_fn(|k| back(b.lin(0.4 + 0.08 * k as f32, 0.8)));
        let mark = fr.current_row.filter(|_| total > 0).map(|row| ((row as f32 + fr.progress) / total as f32).clamp(0., 1.));
        let live = fr.on && list_playing;
        let ambient = twilight_ui::nova::ambient();
        let stage_loading = loading || (!fr.real_levels && self.busy);
        let sp = StagePaint {
            wide,
            cover_x,
            s,
            tide,
            plates: [mix(f.bg, f.ink, 0.62), mix(f.bg, f.ink, 0.4), mix(f.bg, f.ink, 0.22)],
            plate_k,
            spread: 1. + 0.25 * cv,
            sway: if fr.on { fr.pause_k * if has_row { 1. } else { 0. } } else { 0. },
            ring: f.text,
            ripple: if fr.on && has_row { fr.pause_k } else { 0. },
            back: mix(f.bg, f.ink, if f.light { 0.16 } else { 0.2 }),
            front: mix(f.bg, f.ink, if f.light { 0.3 } else { 0.36 }),
            played: f.pill,
            // The ripples, sway and flow are ambient; the loading swell keeps moving.
            clock: if ambient || stage_loading { fr.clock } else { 0. },
            grow_t: if fr.on { fr.enter } else { 100. },
            flow: if has_row { fr.pause_k } else { 0. },
            loading: stage_loading,
            mark,
        };
        if fr.on && ((ambient && (live || (has_row && fr.pause_k > 0.001))) || sp.loading) {
            mo.want.set(true);
        }
        let levels = fr.levels.clone();
        let paint = canvas(|_, _, _| (), move |bounds, _, w, _| paint_stage(w, bounds, &sp, &levels)).absolute().inset_0();

        let stage = if wide {
            let h_min = s + 2. * 36. + tide * 0.5;
            let top_group = div()
                .flex()
                .flex_col()
                .child(rise(kicker, b.out(0.05, 0.8), 12.))
                .child(rise(div().mt(px(14.)).child(headline), b.out(0.1, 0.9), 22.))
                .when_some(about, |d, a| d.child(rise(div().mt(px(10.)).child(a), b.out(0.18, 0.9), 14.)));
            let bottom_group = div().mt(px(22.)).flex().flex_col().gap(px(18.)).child(figures).child(pills);
            div()
                .relative()
                .w_full()
                .rounded(twilight_ui::nova::rad(RADIUS))
                .bg(f.bg)
                .overflow_hidden()
                .child(paint)
                .child(
                    div()
                        .relative()
                        .min_h(px(h_min))
                        .pl(px(pad))
                        .pr(px(cw - cover_x + 36.))
                        .pt(px(pad - 4.))
                        .pb(px(tide + 14.))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(top_group)
                        .child(bottom_group),
                )
                .child(div().absolute().left(px(cover_x)).top_0().bottom(px(tide * 0.5)).flex().items_center().child(cover))
        } else {
            let head = div()
                .flex()
                .items_center()
                .gap(px(18.))
                .child(cover)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .flex_1()
                        .child(rise(kicker, b.out(0.05, 0.8), 12.))
                        .child(rise(div().mt(px(10.)).child(headline), b.out(0.1, 0.9), 18.)),
                );
            div().relative().w_full().rounded(twilight_ui::nova::rad(RADIUS)).bg(f.bg).overflow_hidden().child(paint).child(
                div()
                    .relative()
                    .p(px(pad))
                    .pb(px(tide + 12.))
                    .flex()
                    .flex_col()
                    .child(head)
                    .when_some(about, |d, a| d.child(rise(div().mt(px(16.)).child(a), b.out(0.18, 0.9), 12.)))
                    .child(div().mt(px(18.)).child(figures))
                    .child(div().mt(px(16.)).child(pills)),
            )
        };
        let stage = stage.on_children_prepainted(record("stream-echo-stage"));
        rise(stage, b.out(0., 0.8), 18.)
    }

    /// A stage action: a filled pill for the main action, a tinted one for the rest.
    #[allow(clippy::too_many_arguments)]
    fn echo_pill(
        &mut self,
        id: &'static str,
        label: String,
        icon: u8,
        primary: bool,
        enabled: bool,
        fr: &Frame,
        mo: &Mo,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let f = fr.f;
        let (state, hv) = hover(format!("sd-echo-hv-{id}"), mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let (bg, fg) = if primary { (f.pill, f.on_pill) } else { (f.text.opacity(0.12 + 0.1 * hv), f.text) };
        let mark = match icon {
            0 => posed(play_pause_mark(fg, 13., 0.), 1., 2. * hv, 0.),
            1 => ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(16.)).color(fg).into_any_element(),
            2 => posed(prime_icon("heart", px(15.), fg), 1. + 0.12 * hv, 0., 0.),
            _ => posed(prime_icon("download", px(15.), fg), 1., 0., 1.5 * hv),
        };
        let (el, _) = ctl(id, enabled, w, cx);
        let mut el = el
            .role(Role::Button)
            .aria_label(label.clone())
            .h(px(44.))
            .px(px(22.))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(9.))
            .child(mark)
            .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child(label))
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)));
        if enabled {
            el = el.cursor_pointer().on_hover(track_hover(&state)).on_click(cx.listener(move |s, _: &ClickEvent, w, cx| act(s, w, cx)));
        } else {
            el = el.opacity(0.42);
        }
        waudit(id, posed(el, 1. + 0.035 * hv, 0., 0.)).into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Toolbar: search, count, sort, direction and refresh
    // -----------------------------------------------------------------------------------------

    fn echo_toolbar(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let k = fr.k;
        let tn = fr.tn;
        let wash = fr.wash();
        let b = mo.beat(Some(mo.enter));
        let narrow = fr.cw < 760.;
        let query = d.query.clone();
        let sort = d.sort;
        let desc = d.desc;
        let shown = d.total;
        let all = if d.scope.is_some() { d.count } else { d.card["trackCount"].as_u64().unwrap_or(0) as usize };
        let busy = self.busy;

        // Search.
        let key = "stream-detail-query";
        let input = w.use_keyed_state(key, cx, move |w, cx| SettingsTextInput::new(key.to_owned(), String::new(), w, cx));
        let focus = input.read(cx).focus_handle();
        let focused = focus.is_focused(w);
        let target = cx.entity();
        let change: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |value, _, cx| {
            target.update(cx, |s, cx| s.echo_act(Action::Query(value), cx));
        });
        input.update(cx, |input, _| {
            input.configure_inline(
                &query,
                InlineInputOptions { placeholder: "在歌单中搜索".into(), masked: false, disabled: false, font_size: 14. },
                Some(change),
                None,
            );
            input.set_max_length(None);
            input.set_inline_ink(Some((k.ink, k.mute)));
        });
        let fk = glide("sd-echo-search-focus", if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let to_focus = focus.clone();
        let mut search = div()
            .id("sd-echo-search")
            .h(px(46.))
            .flex_1()
            .min_w(px(220.))
            .when(!narrow, |d| d.max_w(px(520.)))
            .pl(px(18.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&to_focus, cx))
            .child(posed(search_mark(mix(k.mute, tn.accent, fk), 16.), 1. + 0.08 * fk, 0., 0.))
            .child(
                div()
                    .on_children_prepainted(record("stream-detail-query"))
                    .h(px(24.))
                    .flex_1()
                    .min_w_0()
                    .font_family(twilight_ui::nova::hei())
                    .text_color(k.ink)
                    .child(input),
            );
        if !query.is_empty() {
            let (cs, chv) = hover("sd-echo-hv-clear", mo, w, cx);
            let (clear, _) = ctl("stream-detail-clear", true, w, cx);
            search = search.child(waudit(
                "stream-detail-clear",
                clear
                    .role(Role::Button)
                    .aria_label("清除搜索")
                    .size(px(28.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(k.ink.opacity(0.05 + 0.07 * chv))
                    .focus_visible(move |s| s.border_2().border_color(wash))
                    .on_hover(track_hover(&cs))
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.echo_act(Action::Query(String::new()), cx)))
                    .child(cross_mark(mix(k.mute, k.ink, chv), 12.)),
            ));
        }

        // How many songs show.
        // While the first page is still on its way, the list is not "0 of N" yet; show the
        // playlist's own size and let the figure settle once rows land.
        let loading = shown == 0 && (busy || !d.pending.is_empty());
        let shown = if loading { all } else { shown };
        let count_k = glide("sd-echo-count", shown as f32, 0.45, mo, w, cx);
        let count_text = if let Some(progress) = d.progress() {
            progress
        } else if shown == all {
            format!("{} 首", grouped(count_k.round().max(0.) as u64))
        } else {
            format!("{} / {} 首", grouped(count_k.round().max(0.) as u64), grouped(all as u64))
        };
        let count = hei(13., FontWeight::MEDIUM).text_color(k.mute).whitespace_nowrap().child(count_text);

        // Sort, direction and refresh.
        let sorter = self.echo_sort(fr, mo, sort, w, cx);
        let can_flip = sort != "default";
        let (ds, dhv) = hover("sd-echo-hv-direction", mo, w, cx);
        let dhv = if can_flip { dhv } else { 0. };
        let dk = glide("sd-echo-direction", if desc { 1. } else { 0. }, 0.42, mo, w, cx);
        let (dir, _) = ctl("stream-detail-direction", can_flip, w, cx);
        let mut dir = dir
            .role(Role::Button)
            .aria_label(if desc { "降序排列，切换为升序" } else { "升序排列，切换为降序" })
            .size(px(44.))
            .rounded_full()
            .bg(mix(k.field, wash, dhv))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(wash))
            .child(order_mark(mix(k.soft, tn.accent, dhv), 18., dk));
        if can_flip {
            dir = dir.cursor_pointer().on_hover(track_hover(&ds)).on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.echo_act(Action::Direction, cx)));
        } else {
            dir = dir.opacity(0.42);
        }
        let (rs, rhv) = hover("sd-echo-hv-refresh", mo, w, cx);
        let rhv = if busy { 0. } else { rhv };
        let angle = if busy && fr.on {
            mo.want.set(true);
            fr.clock * TAU * 0.8
        } else {
            -0.5 + rhv * PI
        };
        let (refresh, _) = ctl("stream-detail-refresh", !busy, w, cx);
        let mut refresh = refresh
            .role(Role::Button)
            .aria_label(if busy { "正在刷新" } else { "刷新歌单" })
            .size(px(44.))
            .rounded_full()
            .bg(mix(k.field, wash, rhv))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(wash))
            .child(reload_mark(mix(k.soft, tn.accent, if busy { 1. } else { rhv }), 18., angle, 1.7));
        if !busy {
            refresh = refresh.cursor_pointer().on_hover(track_hover(&rs)).on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.echo_act(Action::Refresh, cx)));
        }
        let tools = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(sorter)
            .child(waudit("stream-detail-direction", dir))
            .child(div().w(px(1.)).h(px(20.)).mx(px(2.)).bg(k.hair))
            .child(waudit("stream-detail-refresh", refresh));
        let row = if narrow {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(search.w_full())
                .child(div().flex().items_center().gap(px(12.)).child(count).child(div().flex_1()).child(tools))
        } else {
            div().w_full().flex().items_center().gap(px(18.)).child(search).child(count).child(div().flex_1()).child(tools)
        };
        rise(row, b.out(0.3, 0.9), 14.)
    }

    /// The sort control: a pill that unfolds a short menu under itself.
    fn echo_sort(&mut self, fr: &Frame, mo: &Mo, sort: &'static str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let tn = fr.tn;
        let wash = fr.wash();
        let state = w.use_keyed_state("stream-detail-sort-open", cx, |_, _| false);
        let open = *state.read(cx);
        let (tv_state, tv) = hover("sd-echo-hv-sort", mo, w, cx);
        let flip = glide("sd-echo-sort-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        // A press on the pill while the menu is open closes it on the way down; remember when, so
        // the click that follows does not open it again.
        let shut_at = w.use_keyed_state("sd-echo-sort-shut", cx, |_, _| None::<Instant>);
        let index = SORTS.iter().position(|(key, _)| *key == sort).unwrap_or(0);
        let label = SORTS[index].1;
        let toggle = state.clone();
        let shut_seen = shut_at.clone();
        let keys = state.clone();
        let target = cx.entity();
        let (trigger, _) = ctl("stream-detail-sort", true, w, cx);
        let trigger = trigger
            .role(Role::ComboBox)
            .aria_label("歌单排序方式")
            .aria_expanded(open)
            .cursor_pointer()
            .h(px(44.))
            .pl(px(16.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .on_hover(track_hover(&tv_state))
            .on_click(move |event, w, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                shut_seen.update(cx, |t, _| *t = None);
                if !just_shut {
                    toggle.update(cx, |b, _| *b = !*b);
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                let next = match e.keystroke.key.as_str() {
                    "up" => Some(index.saturating_sub(1)),
                    "down" => Some((index + 1).min(SORTS.len() - 1)),
                    "home" => Some(0),
                    "end" => Some(SORTS.len() - 1),
                    "enter" | "space" | " " => {
                        if !e.is_held {
                            keys.update(cx, |b, _| *b = !*b);
                        }
                        None
                    }
                    "escape" if *keys.read(cx) => {
                        keys.update(cx, |b, _| *b = false);
                        None
                    }
                    _ => return,
                };
                if let Some(i) = next
                    && i != index
                {
                    target.update(cx, |s, cx| s.echo_act(Action::Sort(SORTS[i].0), cx));
                }
                w.prevent_default();
                w.refresh();
                cx.stop_propagation();
            })
            .child(posed(order_mark(mix(k.mute, tn.accent, lit), 14., 0.), 1., 0., 0.))
            .child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, lit)).child(label))
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));

        let mut root = div().relative().flex().flex_col().items_end().child(waudit("stream-detail-sort", trigger));
        if open {
            let at = *w.use_keyed_state("sd-echo-sort-at", cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = state.clone();
            let shut = shut_at.clone();
            let mut menu = div()
                .id("stream-detail-sort-options")
                .role(Role::ListBox)
                .aria_label("排序方式")
                .occlude()
                .w(px(196.))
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
                .font_family(twilight_ui::nova::hei())
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |b, _| *b = false);
                    shut.update(cx, |t, _| *t = Some(Instant::now()));
                    w.refresh();
                });
            for (n, (key, text)) in SORTS.into_iter().enumerate() {
                let chosen = key == sort;
                let (est, ehv) = hover(format!("sd-echo-hv-sort-{key}"), mo, w, cx);
                let sk = glide(format!("sd-echo-sort-tick-{key}"), if chosen { 1. } else { 0. }, 0.32, mo, w, cx);
                let close = state.clone();
                let target = cx.entity();
                let entry = div()
                    .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(format!("stream-detail-sort-{key}"), b, cx))
                    .id(SharedString::from(format!("stream-detail-sort-{key}")))
                    .role(Role::ListBoxOption)
                    .aria_label(text)
                    .aria_selected(chosen)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .h(px(38.))
                    .px(px(12.))
                    .rounded(twilight_ui::nova::rad(13.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .bg(wash.opacity(ehv.max(0.6 * sk)))
                    .focus_visible(move |s| s.bg(wash))
                    .on_hover(track_hover(&est))
                    .on_click(move |_, w, cx| {
                        close.update(cx, |b, _| *b = false);
                        target.update(cx, |s, cx| s.echo_act(Action::Sort(key), cx));
                        w.refresh();
                    })
                    .child(div().w(px(16.)).flex_shrink_0().child(tick_mark(tn.accent, 16., sk, 1.8)))
                    .child(
                        hei(13.5, FontWeight::MEDIUM)
                            .flex_1()
                            .line_height(px(20.))
                            .whitespace_nowrap()
                            .text_color(mix(k.ink, tn.accent, ehv.max(sk)))
                            .child(text),
                    );
                menu = menu.child(rise(entry, mb.out(0.04 + n as f32 * 0.03, 0.36), 6.));
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            root = root.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(52.))
                    .child(deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(5)),
            );
        }
        root.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Selection, empty and loading states
    // -----------------------------------------------------------------------------------------

    fn echo_selection(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let tn = fr.tn;
        let known = d.batch.favorite;
        let favorite_ready = !(known.is_none() && !d.batch.failed);
        let count = d.selection.len();
        let can_add = self.ncm_enabled() && self.active_supports("addTracksToPlaylist");
        let owned = self.ncm_owned_detail();
        let at = *w.use_keyed_state("sd-echo-bulk-at", cx, |_, _| Instant::now()).read(cx);
        let sb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let bk = sb.out(0., 0.5);
        let shown = glide("sd-echo-bulk-count", count as f32, 0.4, mo, w, cx);
        let fg = tn.on_accent;
        let mut bar = div()
            .id("stream-selection-toolbar")
            .role(Role::Toolbar)
            .aria_label("批量操作")
            .w_full()
            .min_h(px(56.))
            .pl(px(24.))
            .pr(px(10.))
            .py(px(8.))
            .rounded(twilight_ui::nova::rad(28.))
            .bg(tn.accent)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mr(px(10.))
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child("已选"))
                    .child(figure(17., FontWeight::SEMIBOLD).text_color(fg).child(grouped(shown.round().max(0.) as u64)))
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child("首")),
            )
            .child(div().flex_1());
        type Act = Box<dyn Fn(&mut Library, &mut Window, &mut Context<Library>)>;
        let mut buttons: Vec<(&'static str, &'static str, u8, bool, Act)> = vec![(
            "stream-batch-favorite",
            if known == Some(true) { "移出应用收藏" } else { "加入应用收藏" },
            0,
            favorite_ready,
            Box::new(|s, _, cx| s.batch_favorite(cx)),
        )];
        buttons.push(("stream-select-all","全选",0,true,Box::new(|s,_,cx|s.batch_select(false,cx))));
        buttons.push(("stream-invert","反选",0,true,Box::new(|s,_,cx|s.batch_select(true,cx))));
        buttons.push(("stream-pick","添加到歌单",0,count>0,Box::new(|s,_,cx|s.batch_pick(cx))));
        buttons.push(("stream-append","加入队列",0,count>0,Box::new(|s,_,cx|s.enqueue_batch(false,cx))));
        buttons.push(("stream-next","下一首播放",0,count>0,Box::new(|s,_,cx|s.enqueue_batch(true,cx))));
        if can_add {
            buttons.push(("stream-ncm-batch-add", "管理网易云歌单", 0, true, Box::new(|s, w, cx| s.ncm_batch(false, w, cx))));
        }
        buttons.push(("stream-batch-remove", if owned { "从歌单移除" } else { "移除" }, 1, true, Box::new(|s, w, cx| s.batch_remove(w, cx))));
        buttons.push((
            "stream-selection-clear",
            "取消",
            2,
            true,
            Box::new(|s, _, cx| {
                if let Some(d) = &mut s.detail {
                    d.selection = Default::default();
                    d.batch = Default::default();
                }
                cx.notify();
            }),
        ));
        let danger = hex(0xe5484d);
        for (i, (id, text, style, enabled, act)) in buttons.into_iter().enumerate() {
            let (state, hv) = hover(format!("sd-echo-hv-{id}"), mo, w, cx);
            let hv = if enabled { hv } else { 0. };
            let bg = match style {
                1 => mix(fg.opacity(0.12), danger, hv),
                2 => fg.opacity(0.14 * hv),
                _ => fg.opacity(0.12 + 0.12 * hv),
            };
            let tc = if style == 1 { mix(fg, hex(0xffffff), hv) } else { fg };
            let (el, _) = ctl(id, enabled, w, cx);
            let mut el = el
                .role(Role::Button)
                .aria_label(text)
                .h(px(38.))
                .px(px(15.))
                .rounded_full()
                .flex()
                .items_center()
                .bg(bg)
                .when(style == 2, |d| d.border_1().border_color(fg.opacity(0.45)))
                .focus_visible(move |s| s.border_2().border_color(fg))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(tc).child(text));
            if enabled {
                el = el.cursor_pointer().on_hover(track_hover(&state)).on_click(cx.listener(move |s, _: &ClickEvent, w, cx| act(s, w, cx)));
            } else {
                el = el.opacity(0.5);
            }
            bar = bar.child(rise(waudit(id, el), sb.out(0.08 + i as f32 * 0.03, 0.45), 8.));
        }
        posed(bar.opacity(bk), 0.97 + 0.03 * bk, 0., 12. * (1. - bk))
    }

    fn echo_empty(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let tn = fr.tn;
        let b = mo.beat(Some(mo.enter));
        let set = tn.set();
        let searching = self.detail.as_ref().is_some_and(|d| !d.query.is_empty());
        let (title, body) = if searching {
            ("没有匹配的歌曲", "试试其他关键词，或清除搜索查看整个列表。")
        } else {
            match fr.kind {
                "ranking" => ("还没有听歌排行", "多听几首歌，常听的曲目会排在这里。"),
                "liked" => ("收藏夹还是空的", "遇到喜欢的歌时点一下心形，它就会出现在这里。"),
                "rec" => ("暂时没有推荐曲目", "稍后刷新看看，新的推荐会出现在这里。"),
                _ => ("这里还没有可播放的曲目", "来源暂时没有返回歌曲，可以稍后刷新再试。"),
            }
        };
        let mut marks = div().h(px(56.)).flex().items_end().gap(px(10.));
        for (i, (kind, side)) in [(0usize, 30.), (1, 40.), (3, 28.)].into_iter().enumerate() {
            let pk = back(b.lin(0.3 + i as f32 * 0.09, 0.7));
            marks = marks.child(posed(glyph(kind, set[i].0, side), pk.max(0.01), 0., 0.));
        }
        let button = searching.then(|| {
            let (state, hv) = hover("sd-echo-hv-empty", mo, w, cx);
            let (el, _) = ctl("stream-echo-empty-action", true, w, cx);
            let el = el
                .role(Role::Button)
                .aria_label("清除搜索")
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.echo_act(Action::Query(String::new()), cx)))
                .mt(px(22.))
                .h(px(44.))
                .px(px(24.))
                .rounded_full()
                .bg(mix(tn.wash, tn.accent, hv))
                .flex()
                .items_center()
                .gap(px(10.))
                .focus_visible(move |s| s.border_2().border_color(tn.accent))
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(mix(tn.accent, tn.on_accent, hv)).child("清除搜索"))
                .child(posed(arrow(mix(tn.accent, tn.on_accent, hv), 1.5).w(px(14.)).h(px(9.)), 1., 3. * hv, 0.));
            posed(el, 1. + 0.03 * hv, 0., 0.)
        });
        let panel = div()
            .w_full()
            .mt(px(twilight_ui::nova::space(22.)))
            .py(px(64.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(marks)
            .child(hei(20., FontWeight::BOLD).mt(px(22.)).text_color(k.ink).child(title))
            .child(hei(14., FontWeight::MEDIUM).mt(px(6.)).text_color(k.mute).text_center().child(body))
            .when_some(button, |d, b| d.child(b));
        rise(panel, b.out(0.45, 0.9), 16.)
    }

    /// Rows still arriving: soft blocks that breathe in a wave down the list.
    fn echo_skeleton(&self, fr: &Frame, mo: &Mo) -> AnyElement {
        let mut col = div().mt(px(twilight_ui::nova::space(18.))).w_full().flex().flex_col().border_t_1().border_color(fr.k.hair).pt(px(6.));
        for i in 0..7 {
            col = col.child(Self::ghost_row(fr, mo, i));
        }
        col.into_any_element()
    }

    fn ghost_row(fr: &Frame, mo: &Mo, i: usize) -> Div {
        let k = fr.k;
        let pulse = if fr.on {
            mo.want.set(true);
            0.5 + 0.5 * (fr.clock * 2.6 - i as f32 * 0.45).sin()
        } else {
            0.5
        };
        let block = mix(k.field, k.ink, if k.dark { 0.05 } else { 0.035 } * (0.6 + 0.4 * pulse));
        let index_w = if fr.cols.narrow { 44. } else { 56. };
        let widths = [0.42, 0.3, 0.5, 0.36, 0.46, 0.28, 0.4];
        div().w_full().h(px(row_h() + 4.)).py(px(2.)).child(
            div()
                .h(px(row_h()))
                .flex()
                .items_center()
                .child(div().w(px(index_w)).flex().justify_center().child(div().w(px(14.)).h(px(8.)).rounded_full().bg(block)))
                .child(div().size(px(44.)).rounded(twilight_ui::nova::rad(10.)).bg(block))
                .child(
                    div()
                        .flex_1()
                        .pl(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().w(relative(widths[i % 7])).h(px(10.)).rounded_full().bg(block))
                        .child(div().w(relative(widths[(i + 3) % 7] * 0.6)).h(px(8.)).rounded_full().bg(block)),
                )
                .child(div().w(px(76.)).pr(px(22.)).flex().justify_end().child(div().w(px(32.)).h(px(8.)).rounded_full().bg(block))),
        )
    }

    // -----------------------------------------------------------------------------------------
    // Rows
    // -----------------------------------------------------------------------------------------

    pub(super) fn echo_track(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fr) = self.echo.frame.clone() else {
            return div().into_any_element();
        };
        let heart = self.row_heart(i, &fr.palette, cx);
        let mo = fr.mo(fr.enter);
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let display = d.parts.track_display(i).unwrap_or(i);
        let last = display + 1 == d.parts.len(d.total);
        let Some(track) = d.row(i).cloned() else {
            self.fetch(i, false, cx);
            let ghost = Self::ghost_row(&fr, &mo, display);
            if fr.on && mo.want.get() && w.is_window_active() {
                w.request_animation_frame();
            }
            return Self::echo_finish(&fr, ghost.into_any_element(), last);
        };
        let selected = d.selection.contains(i);
        let scope_provider = d.scope.as_ref().map(|s| s.scope.provider.clone());
        let id = string(&track, "id");
        let title = string(&track, "title");
        let current = self.current.as_ref().is_some_and(|(key, _)| key == &id);
        let cover_url = self.css_cover(&track, twilight_core::ArtworkSize::Row);
        let k = fr.k;
        let tn = fr.tn;
        let accent = tn.accent;
        let wash = fr.wash();

        let (hv_state, hv) = hover(format!("sd-echo-hv-{i}-{id}"), &mo, w, cx);
        let sel = glide(format!("sd-echo-sel-{i}-{id}"), if selected { 1. } else { 0. }, 0.32, &mo, w, cx);
        let cur = glide(format!("sd-echo-cur-{i}-{id}"), if current { 1. } else { 0. }, 0.5, &mo, w, cx);

        let element = div().id(("stream-row", i));
        let focus_key = format!("streaming-focus-{}", gpui::Element::id(&element).unwrap());
        let focus = w.use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let ring = focus.is_focused(w) && w.last_input_was_keyboard();
        let key_focus = focus.clone();
        let mut row = element
            .track_focus(&focus.clone().tab_stop(true))
            .tab_stop(true)
            .role(Role::Row)
            .aria_selected(selected)
            .aria_label(format!("{} · {}，按回车播放，空格选择", title, string(&track, "artist")))
            .relative()
            .w_full()
            .h(px(row_h()))
            .flex()
            .items_center()
            .rounded(twilight_ui::nova::rad(16.))
            .cursor_pointer()
            .on_hover(track_hover(&hv_state))
            .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| s.row_key(i, &key_focus, e, w, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                    s.row_menu(i, e.position, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| s.row_click(i, e, cx)));

        // Fills: the pointer's wash, the playing song's colour and the selection.
        if hv > 0.001 {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(k.ink.opacity((if k.dark { 0.06 } else { 0.045 }) * hv)));
        }
        if cur > 0.001 {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(tn.wash.opacity(tn.wash.a * cur * 1.2)));
        }
        if sel > 0.001 {
            row = row
                .child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(accent.opacity(0.13 * sel)))
                .child(div().absolute().left_0().top(px(row_h() / 2. - 16. * sel)).w(px(3.)).h(px(32. * sel)).rounded_full().bg(accent));
        }

        // Number or the play disc.
        let index_w = if fr.cols.narrow { 44. } else { 56. };
        let pid = format!("stream-recording-button-{i}");
        let pfocus = w
            .use_keyed_state(SharedString::from(format!("streaming-focus-{pid}")), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let pring = pfocus.is_focused(w) && w.last_input_was_keyboard();
        let (pv_state, pv) = hover(format!("sd-echo-hv-play-{i}-{id}"), &mo, w, cx);
        let reveal = hv.max(if pring { 1. } else { 0. });
        let mark_pause = if current { fr.pause_k } else { 0. };
        let play = div()
            .id(SharedString::from(pid))
            .track_focus(&pfocus.tab_stop(true))
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(if current { "正在播放".to_owned() } else { format!("播放 {title}") })
            .on_hover(track_hover(&pv_state))
            .relative()
            .size(px(32.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if current {
                    s.echo_toggle(cx);
                } else {
                    s.play(i, false, false, cx);
                }
            }))
            .child(div().absolute().top_0().left_0().size(px(32.)).rounded_full().bg(mix(accent.opacity(0.14), accent, pv)))
            .when(pring, |d| d.child(div().absolute().inset_0().rounded_full().border_2().border_color(accent)))
            .child(posed(play_pause_mark(mix(accent, tn.on_accent, pv), 12., mark_pause), 1., if mark_pause > 0.5 { 0. } else { 1. }, 0.));
        let play = div()
            .on_children_prepainted(move |b, w, cx| {
                twilight_ui::audit::record(format!("stream-row-play-{i}"), b.clone(), cx);
                twilight_ui::audit::record(format!("stream-recording-button-{i}"), b.clone(), cx);
                twilight_ui::audit::record(format!("window:{:?}:stream-recording-button-{i}", w.window_handle().window_id()), b, cx);
            })
            .child(posed(play.opacity(reveal), 0.55 + 0.45 * reveal, 0., 0.));
        let index_cell = div()
            .relative()
            .w(px(index_w))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity((1. - reveal).max(0.))
                    .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.mute, accent, cur)).child((display + 1).to_string())),
            )
            .child(play);
        row=if d.selection.managing {row.child(div().w(px(index_w)).flex().justify_center().text_size(px(18.)).text_color(accent).child(if selected{"☑"}else{"☐"}))}else{row.child(index_cell)};

        // Cover.
        let cover = match cover_url.as_deref().filter(|u| !u.trim().is_empty()) {
            Some(_) => CoverImg::new(cover_url.clone(), px(44.), px(10.)).cached_thumbnail().into_any_element(),
            None => {
                let set = tn.set();
                let pick = title.chars().map(|c| c as usize).sum::<usize>() % 3;
                div()
                    .size(px(44.))
                    .rounded(twilight_ui::nova::rad(10.))
                    .bg(set[pick].0)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei(17., FontWeight::BOLD).line_height(px(20.)).text_color(set[pick].1).child(initial(&title)))
                    .into_any_element()
            }
        };
        row = row.child(div().w(px(44.)).h(px(44.)).flex_shrink_0().child(posed(cover, 1. + 0.06 * hv, 0., 0.)));

        // Title and artists.
        let mut info_track = track.clone();
        if info_track["source"].as_str().is_none_or(str::is_empty)
            && let Some(provider) = &scope_provider
        {
            info_track["source"] = json!(provider);
        }
        let (title_el, _) = ctl(format!("stream-row-title-{i}"), true, w, cx);
        let title_el = typed(title_el, 14.5, if current { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .role(Role::Button)
            .min_w_0()
            .truncate()
            .text_color(mix(k.ink, accent, cur))
            .hover(move |s| s.text_color(accent))
            .focus_visible(move |s| s.bg(wash))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                (s.signal)(Signal::TrackInfo(info_track.clone()));
            }))
            .child(title.clone());
        let artist_color = mix(k.mute, k.soft, hv);
        let mut names = div().flex().items_center().min_w_0().overflow_hidden().text_color(artist_color);
        let artists = super::ncm_sections::track_artists(&track);
        if artists.is_empty() {
            names = names.child(typed(div(), 12.5, FontWeight::MEDIUM).min_w_0().truncate().child("未知艺人"));
        }
        for (n, artist) in artists.into_iter().enumerate() {
            if n > 0 {
                names = names.child(hei(12.5, FontWeight::MEDIUM).flex_shrink_0().px(px(4.)).child("/"));
            }
            let name = string(&artist, "name");
            let (el, _) = ctl(format!("stream-row-artist-{i}-{n}"), true, w, cx);
            names = names.child(
                typed(el, 12.5, FontWeight::MEDIUM)
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(move |s| s.text_color(accent))
                    .focus_visible(move |s| s.bg(wash))
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.open_track_artist_ref(artist.clone(), cx);
                    }))
                    .child(name),
            );
        }
        let words = div().flex().flex_col().justify_center().min_w_0().child(div().flex().min_w_0().child(title_el)).child(names);
        row = row.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pl(px(14.)).pr(px(16.)).child(posed(words, 1., 3. * hv, 0.)));

        // Album.
        if fr.cols.album {
            let album = string(&track, "album");
            let cell = div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pr(px(16.)).flex();
            let cell = if album.is_empty() {
                cell.child(typed(div(), 13., FontWeight::MEDIUM).text_color(k.mute).child("—"))
            } else {
                let album_track = track.clone();
                let (el, _) = ctl(format!("stream-row-album-{i}"), true, w, cx);
                cell.child(
                    typed(el, 13., FontWeight::MEDIUM)
                        .role(Role::Button)
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .text_color(mix(k.soft, k.ink, hv))
                        .hover(move |s| s.text_color(accent))
                        .focus_visible(move |s| s.bg(wash))
                        .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            s.open_track_album(&album_track, cx);
                        }))
                        .child(album),
                )
            };
            row = row.child(cell);
        }

        // Source heart.
        if fr.cols.hearts {
            row = row.child(div().w(px(44.)).flex_shrink_0().flex().justify_center().children(heart));
        }

        // Length.
        let seconds = track["duration"].as_f64().unwrap_or(0.).max(0.);
        row = row.child(
            div()
                .w(px(76.))
                .pr(px(22.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.soft, k.ink, hv.max(cur))).child(clock_text(seconds))),
        );

        // The playing song's progress, a thread along the bottom of its row.
        if cur > 0.001 {
            row = row.child(
                div()
                    .absolute()
                    .left(px(18.))
                    .right(px(18.))
                    .bottom(px(1.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(accent.opacity(0.16 * cur))
                    .child(div().h_full().w(relative(fr.progress)).rounded_full().bg(accent.opacity(cur))),
            );
        }
        if ring {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).border_2().border_color(accent.opacity(0.7)));
        }

        let wrapper = audit(&format!("stream-row-{i}"), row).w_full().h(px(row_h() + 4.)).py(px(2.));
        let mut el = wrapper.into_any_element();
        if fr.on && display < REVEAL_ROWS {
            let x = (fr.list_t - fr.list_delay - display as f32 * 0.028) / 0.7;
            if x < 1. {
                mo.want.set(true);
                el = rise(div().w_full().child(el), expo(x.max(0.)), 16.);
            }
        }
        let live = current && fr.playing;
        if fr.on && (live || mo.want.get()) && w.is_window_active() {
            w.request_animation_frame();
        }
        Self::echo_finish(&fr, el, last)
    }

    /// Centres a row in the page column; the last row carries the space under the player.
    fn echo_finish(fr: &Frame, row: AnyElement, last: bool) -> AnyElement {
        let row = Self::echo_column(fr, row);
        if last {
            div().w_full().child(row).child(stage::BottomSpace).into_any_element()
        } else {
            row.into_any_element()
        }
    }
}
