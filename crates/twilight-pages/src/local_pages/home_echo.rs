//! Echo home: the default preset's flat landing page.
//!
//! One idea carries the page: the current record and its echo. The first screen is a sheet of
//! pale paper tinted by the cover. The cover sits on it as a crisp square, and beside it the
//! same picture is printed again as a halftone in the cover's own ink, dot for dot, thinning
//! out towards the words. While music plays a slow swell rolls through the dots, away from the
//! cover. Below it the library is read as figures,
//! then a shelf of new records that slide out of their sleeves, a ring chart of what is on
//! repeat and a dot calendar of this month's listening.
//!
//! Every word is a real label in the UI language; there are no decorative Latin captions.
//! The cover colour also tints the rest of the page and crossfades when the track changes.
//!
//! Motion is derived from time during render. Frames are only requested while something is
//! moving: the entrance, a section revealing itself, a hover transition, a colour or halftone
//! crossfade, or the swell while music plays and the stage is on screen.

use super::super::LocalPagesView;
use super::super::echo_kit::*;
use super::super::echo_wordmark::wordmark;
use super::super::types::*;
use super::HomeRenderCtx;
use crate::home_text::TrackedText;
use chrono::{Datelike, NaiveDate};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, Pixels, Role, SharedString, Window, canvas, div, fill, img, point,
    px, relative, size,
};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Instant;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveThemeState, ThemeIcon, l, resolve_image_source};

/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.2;

/// Page colours from the theme: paper, ink and hairlines.
#[derive(Clone, Copy)]
struct Kit {
    dark: bool,
    page: Hsla,
    ink: Hsla,
    mute: Hsla,
    hair: Hsla,
    faint: Hsla,
}

impl Kit {
    fn new(h: &HomeRenderCtx<'_>, theme: &ActiveThemeState) -> Self {
        let page = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..h.home_ink };
        Self {
            dark: h.dark,
            page,
            ink,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            hair: ink.opacity(twilight_ui::nova::hair(if h.dark { 0.12 } else { 0.1 })),
            faint: ink.opacity(if h.dark { 0.07 } else { 0.05 }),
        }
    }
}

/// Interpolated playback position, so the progress ring moves every frame between ticks.
struct Clock {
    id: String,
    pos: f64,
    at: Instant,
    playing: bool,
}

/// How far the swell has rolled away from the cover. It only advances while music plays, so a
/// pause freezes it where it is.
struct Flow {
    d: f64,
    at: Instant,
}

/// A readable format name from a library badge or a decoder name ("mp3float" → "MP3"), and
/// whether the format is lossy, where a decoder's sample depth says nothing about the file.
pub(in crate::local_pages) fn codec_label(raw: &str) -> Option<(String, bool)> {
    let first = badge_format(raw).to_ascii_lowercase();
    if first.is_empty() {
        return None;
    }
    let s = first.strip_prefix("lib").unwrap_or(&first);
    let s = s.strip_suffix("_fixed").or_else(|| s.strip_suffix("_float")).or_else(|| s.strip_suffix("float")).unwrap_or(s);
    let name = if s.starts_with("pcm") {
        "PCM".to_string()
    } else if s.starts_with("dsd") {
        "DSD".to_string()
    } else if s.starts_with("wmav") {
        "WMA".to_string()
    } else if s == "vorbis" {
        "OGG".to_string()
    } else {
        s.to_ascii_uppercase()
    };
    let lossy = matches!(name.as_str(), "MP3" | "MP2" | "AAC" | "M4A · AAC" | "OPUS" | "OGG" | "WMA" | "AC3" | "EAC3");
    Some((name, lossy))
}

/// Days in a row with listening, ending today, or yesterday when today is still quiet.
fn listening_streak(h: &HomeRenderCtx<'_>) -> u32 {
    let days = &h.m.home_shelves.days;
    let heard = |d: NaiveDate| days.get(&d.to_string()).is_some_and(|s| *s > 0.);
    let mut d = h.now.date_naive();
    if !heard(d) {
        match d.pred_opt() {
            Some(p) => d = p,
            None => return 0,
        }
    }
    let mut n = 0;
    while heard(d) && n < 10_000 {
        n += 1;
        match d.pred_opt() {
            Some(p) => d = p,
            None => break,
        }
    }
    n
}

/// The current month as seconds listened per day.
struct Month {
    first: NaiveDate,
    today: u32,
    secs: Vec<f64>,
}

fn month_days(h: &HomeRenderCtx<'_>) -> Month {
    let today = h.now.date_naive();
    let first = today.with_day(1).unwrap_or(today);
    let secs = (1..=31)
        .map_while(|d| NaiveDate::from_ymd_opt(first.year(), first.month(), d))
        .map(|d| h.m.home_shelves.days.get(&d.to_string()).copied().unwrap_or(0.).max(0.))
        .collect();
    Month { first, today: today.day(), secs }
}

/// Stage layout: the cover on the right over its echo, a cover-sized halftone square on the same
/// baseline slid partly under the cover. Wide: the words on the left. Stacked: the pair on top,
/// the words below.
///
/// The streaming home lays its stage out with this too, so the two landing pages line up.
#[derive(Clone, Copy)]
pub(in crate::local_pages) struct Stage {
    pub w: f32,
    pub h: f32,
    pub r: f32,
    /// The cover square: left, top and side.
    pub cover: (f32, f32, f32),
    /// Dots across the echo; each dot prints one cell of the cover.
    n: usize,
    /// Left edge of the echo; its right part lies under the cover.
    echo: f32,
    /// The echo is blank left of `from`, clear of the words, and fully inked over the last
    /// stretch before it slips under the cover.
    from: f32,
    pub stacked: bool,
    pub tx: f32,
    pub tw: f32,
    pub ty: f32,
    pub pad: f32,
}
impl Stage {
    fn pitch(&self) -> f32 {
        self.cover.2 / self.n as f32
    }

    pub fn cover_r(&self) -> f32 {
        (self.cover.2 * 0.05).clamp(10., 14.).round()
    }

    fn ink_fade(&self, x: f32) -> f32 {
        let full = self.from + (self.cover.0 - self.from) * 0.7;
        let t = ((x - self.from) / (full - self.from).max(1.)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    /// Whether a dot of radius `r` lies wholly out of sight under the cover, rounded corners
    /// included: dots the corners uncover still print.
    fn under_cover(&self, x: f32, y: f32, r: f32) -> bool {
        let (cx, cy, s) = self.cover;
        x - r >= cx && x + r <= cx + s && y - r >= cy && y + r <= cy + s && clear_of_corners(x - cx, y - cy, r, s, s, self.cover_r())
    }
}

/// The echo slides under the cover with about three fifths in view, at roughly 9px a dot. The
/// cover's edge cuts a column of dots short of its middle, so the echo reads as running on
/// beneath it rather than stopping beside it.
fn echo_grid(cover_x: f32, s: f32) -> (usize, f32) {
    let n = (s / 9.).round().max(12.) as usize;
    let shown = (n as f32 * 0.6).round();
    (n, cover_x - (shown + 0.6) * (s / n as f32))
}

pub(in crate::local_pages) fn stage_geometry(cw: f32, vh: f32) -> Stage {
    if cw >= 720. {
        let h = (vh * 0.42).clamp(320., 380.).round();
        let m = (h * 0.14).round();
        let s = h - m * 2.;
        let cover = (cw - m - s, m, s);
        let tx = 48.;
        let tw = (cover.0 - tx - 300.).clamp(260., 560.);
        let (n, echo) = echo_grid(cover.0, s);
        let from = echo.max(tx + tw + 28.);
        Stage { w: cw, h, r: 28., cover, n, echo, from, stacked: false, tx, tw, ty: 42., pad: 40. }
    } else {
        let s = (cw * 0.42).clamp(140., 232.).round();
        let top = 32.;
        let tx = 28.;
        let cover = ((cw - tx - s).round(), top, s);
        let ty = top + s + 40.;
        let h = ty + 300.;
        let (n, echo) = echo_grid(cover.0, s);
        Stage { w: cw, h, r: 24., cover, n, echo, from: echo.max(0.), stacked: true, tx, tw: cw - tx * 2., ty, pad: 30. }
    }
}

// ---------------------------------------------------------------------------------------------
// Stage pieces both landing pages draw with
// ---------------------------------------------------------------------------------------------

/// What the echo prints this frame.
pub(in crate::local_pages) struct Print {
    /// The screen it is leaving, the one it is heading to, and how far along it is.
    pub screen: (Option<Rc<Screen>>, Option<Rc<Screen>>, f32),
    pub ink: Hsla,
    pub dark: bool,
    /// Nothing is featured: the placeholder spot prints in the cover's place too.
    pub spot: bool,
    /// The entrance, 0 to 1.
    pub grow: f32,
    /// How strongly music makes it swell, 0 to 1.
    pub swell: f32,
    pub phase: f32,
}

/// Distance between two crests of the swell.
const WAVE: f32 = 210.;

/// How far the swell has rolled, within one wavelength.
pub(in crate::local_pages) fn flow(key: &'static str, play_k: f32, mo: &Mo, w: &mut Window, cx: &mut App) -> f32 {
    let state = w.use_keyed_state(key, cx, |_, _| Flow { d: 0., at: Instant::now() });
    // An ambient swell: paced by the look, and still when ambient motion is off.
    let speed = (34. * play_k * twilight_ui::nova::pace()) as f64;
    let on = mo.on && twilight_ui::nova::ambient();
    let travelled = state.update(cx, |f, _| {
        let dt = f.at.elapsed().as_secs_f64().min(0.1);
        f.at = Instant::now();
        if on {
            f.d += dt * speed;
        }
        f.d
    });
    (travelled % WAVE as f64) as f32
}

/// The screen to print: the featured cover's, morphing from the previous one. A track
/// without a cover, or no track, prints a soft spot.
pub(in crate::local_pages) fn screen_fade(key: &'static str, cover: Option<&str>, mo: &Mo, w: &mut Window, cx: &mut App) -> (Option<Rc<Screen>>, Option<Rc<Screen>>, f32) {
    let target = match cover.filter(|s| !s.trim().is_empty()) {
        Some(url) => cover_info(url, w, cx).ok().map(|info| (url.to_string(), info.screen.clone().unwrap_or_else(spot_screen))),
        None => Some((String::new(), spot_screen())),
    };
    let state = w.use_keyed_state(key, cx, |_, _| ScreenFade { key: None, from: None, to: None, at: Instant::now() });
    let on = mo.on;
    let (from, to, k, moving) = state.update(cx, |s, _| {
        if let Some((key, screen)) = target
            && s.key.as_deref() != Some(key.as_str())
        {
            // A change mid-morph starts from the screen it was heading to.
            s.from = s.to.take();
            s.to = Some(screen);
            s.key = Some(key);
            s.at = Instant::now();
        }
        let x = s.at.elapsed().as_secs_f32() / TONE_SECS;
        if !on {
            return (None, s.to.clone(), 1., false);
        }
        (s.from.clone(), s.to.clone(), cubic_io(x), x < 1.)
    });
    if moving {
        mo.want.set(true);
    }
    (from, to, k)
}

/// The card and what is printed on it.
///
/// The cover again, as a square dot screen in the cover's mid colour: one dot per cell, its
/// area following the cell's tone. Dots never quite touch, so the grid always shows. The echo
/// thins out towards the words and runs on under the cover, which hides its densest part.
/// While music plays a slow swell rolls through the dots away from the cover. Without a track
/// the placeholder spot prints twice, in the cover's place and as its echo, which then stops
/// short of the spot.
pub(in crate::local_pages) fn stage_ground(g: &Stage, paper: Hsla, card_k: f32, print: Print, w: &Window, cx: &App) -> Vec<AnyElement> {
    let g = *g;
    let card = div().absolute().inset_0().rounded(px(g.r)).bg(paper).opacity(card_k).into_any_element();
    let Print { screen: (from, to, morph), ink: ink_c, dark, spot, grow, swell, phase } = print;
    if !spot && let Some(image) = ActiveThemeState::for_window(w, cx).and_then(|t| t.home_feature_image()) {
        let (center, height) = if g.stacked {
            (g.cover.0 * 0.55, (g.cover.0 * 1.1).min(g.ty - 16.))
        } else {
            let gap = g.cover.0 - (g.tx + g.tw);
            (g.cover.0 - gap * 0.5, g.h.min(gap * 1.65))
        };
        return vec![card, super::feature_backdrop(image, center, height, paper, dark).opacity(card_k).into_any_element()];
    }
    let swell = 0.4 * swell;
    // The echo is ornament the look can turn off; the spot standing in for a missing
    // cover still prints.
    let copies: &'static [bool] = match (spot, twilight_ui::nova::halftone()) {
        (true, true) => &[true, false],
        (true, false) => &[false],
        (false, true) => &[true],
        (false, false) => &[],
    };
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let o = bounds.origin;
            let (cx0, cy0, s) = g.cover;
            // The look's density re-screens the same square.
            let n = ((s / twilight_ui::nova::pitch(g.pitch())).round() as usize).max(1);
            let p = if n == g.n { g.pitch() } else { s / n as f32 };
            let reach = (cx0 - g.from).max(1.);
            // Test row centers against the clip expanded by the largest themed
            // dot radius plus a pixel for snapping. Edge dots may still bleed in.
            let clip = w.content_mask().bounds.dilate(px(twilight_ui::nova::dot(p * 0.5) + 1.));
            if o.y + px(cy0 + s) < clip.top() || o.y + px(cy0) > clip.bottom() {
                return;
            }
            for &echo in copies {
                let left = if echo { g.echo } else { cx0 };
                let paint = |w: &mut Window| {
                    for j in 0..n {
                        let v = (j as f32 + 0.5) / n as f32;
                        let dy = cy0 + v * s;
                        if o.y + px(dy) < clip.top() || o.y + px(dy) > clip.bottom() {
                            continue;
                        }
                        for i in 0..n {
                            let u = (i as f32 + 0.5) / n as f32;
                            let dx = left + u * s;
                            if echo && (g.under_cover(dx, dy, p * 0.5) || spot && dx + p * 0.5 > cx0) {
                                continue;
                            }
                            let fade = if echo { g.ink_fade(dx) } else { 1. };
                            if fade <= 0.002 {
                                continue;
                            }
                            let sample = |s: &Option<Rc<Screen>>| s.as_ref().map_or(0., |s| s.at(u, v, dark));
                            let ink = if morph == 1. {
                                sample(&to)
                            } else {
                                let start = sample(&from);
                                start + (sample(&to) - start) * morph
                            };
                            if ink <= 0.002 {
                                continue;
                            }
                            // Entrance: the echo prints outwards from the cover.
                            let away = cx0 - dx;
                            let e = expo(grow * 1.9 - away.max(0.) / reach * 0.9);
                            let roll = 1. + swell * (TAU * (away - phase) / WAVE).sin();
                            let area = ((ink * fade).clamp(0., 1.) * 0.86 * roll).min(1.) * e;
                            let r = twilight_ui::nova::dot(p * 0.5 * area.sqrt());
                            if r < 0.45 || !clear_of_corners(dx, dy, r, g.w, g.h, g.r) {
                                continue;
                            }
                            let d = px(r * 2.);
                            w.paint_quad(fill(Bounds::new(point(o.x + px(dx - r), o.y + px(dy - r)), size(d, d)), ink_c).corner_radii(px(r)));
                        }
                    }
                };
                // A grid of disjoint dots can share a draw order. Custom sizes can overlap.
                if twilight_ui::nova::dot(p) <= p {
                    w.paint_layer(paint);
                } else {
                    paint(w);
                }
            }
        },
    )
    .absolute()
    .inset_0();
    vec![card, paint.into_any_element()]
}

/// The stage's headline: as large as the room between the status line and the transport allows.
pub(in crate::local_pages) fn stage_title(id: &'static str, title: &str, g: &Stage, ink: Hsla) -> Div {
    let room = (g.h - g.pad - 100. - 20.) - (g.ty + 24. + 16. + 12. + 24.);
    let sizes: &[f32] = if g.stacked { &[40., 34., 30., 26.] } else { &[54., 48., 42., 38., 34., 30., 27.] };
    let ts = sizes
        .iter()
        .map(|&s| twilight_ui::nova::title(s))
        .find(|&s| {
            let tw = text_width(title, twilight_ui::nova::text(s));
            let lines = if tw <= g.tw * 0.96 { 1. } else { 2. };
            tw <= g.tw * 1.85 && lines * (s * 1.18).round() <= room
        })
        .unwrap_or(twilight_ui::nova::title(*sizes.last().unwrap()));
    hei(ts, FontWeight::BOLD)
        .mt(px(16.))
        .w(px(g.tw))
        .line_height(px((ts * 1.18).round()))
        .text_color(ink)
        .child(TrackedText::new(id, title.to_string()).tracking(px(-(ts * 0.015).min(1.))).line_clamp(2))
}

/// Playback position between the engine's ticks, so progress moves every frame.
#[allow(clippy::too_many_arguments)]
pub(in crate::local_pages) fn playhead(key: &'static str, id: &str, reported: f64, playing: bool, duration: f64, mo: &Mo, w: &mut Window, cx: &mut App) -> f64 {
    if !mo.on {
        return reported;
    }
    let state = w.use_keyed_state(key, cx, |_, _| Clock { id: String::new(), pos: reported, at: Instant::now(), playing });
    state.update(cx, |c, _| {
        let predicted = c.pos + if c.playing { c.at.elapsed().as_secs_f64() } else { 0. };
        if c.id != id || c.playing != playing || (predicted - reported).abs() > 0.9 {
            c.id = id.to_string();
            c.pos = reported;
            c.at = Instant::now();
            c.playing = playing;
            return reported;
        }
        if duration > 0. { predicted.min(duration) } else { predicted }
    })
}

/// A flat record: black disc, two grooves, the cover as its label.
pub(in crate::local_pages) fn vinyl(cover: Option<&str>, side: f32, spinning: bool, mo: &Mo) -> Div {
    let d = side * 0.94;
    let inset = (side - d) / 2.;
    let label = d * 0.36;
    let groove = hex(0x2c2c31);
    let shine = if spinning && mo.on { 0.5 + 0.5 * (mo.loop_clock() * 3.).sin() } else { 0.5 };
    let mut el = div()
        .absolute()
        .left(px(inset))
        .top(px(inset))
        .size(px(d))
        .rounded_full()
        .bg(hex(0x131315))
        .flex()
        .items_center()
        .justify_center();
    for f in [0.86_f32, 0.7] {
        el = el.child(
            div()
                .absolute()
                .left(px(d * (1. - f) / 2.))
                .top(px(d * (1. - f) / 2.))
                .size(px(d * f))
                .rounded_full()
                .border_1()
                .border_color(groove.opacity(0.7 + 0.3 * shine)),
        );
    }
    el.child(
        div()
            .relative()
            .size(px(label))
            .rounded_full()
            .bg(hex(0x3a3a40))
            .when_some(cover.filter(|s| !s.trim().is_empty()), |d, src| {
                d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded_full().object_fit(ObjectFit::Cover))
            })
            .child(div().absolute().left(px(label / 2. - 3.)).top(px(label / 2. - 3.)).size(px(6.)).rounded_full().bg(hex(0x131315))),
    )
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

impl LocalPagesView {
    pub(super) fn render_echo_home(&self, h: &HomeRenderCtx<'_>, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let k = {
            let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
            Kit::new(h, theme)
        };
        let on = self.home_chrome.motion && !cx.reduce_motion() && self.home_visual_frame.is_none();
        let started = *w.use_keyed_state("echo-home-entrance", cx, |_, _| Instant::now()).read(cx);
        // As `Mo::entrance`: the look's pace scales every clock, and with the entrance off
        // the page starts settled.
        let pace = twilight_ui::nova::pace();
        let enter = if on && twilight_ui::nova::entrance() { started.elapsed().as_secs_f32() * pace } else { 100. };
        let clock = self.home_visual_frame.unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32() * pace);
        let mo = Mo { on, enter, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };
        if on && enter < ENTER_END {
            mo.want.set(true);
        }
        let tn = self.echo_tone(h, &k, &mo, w, cx);

        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .font_family(twilight_ui::nova::hei())
            .text_color(k.ink)
            .child(self.echo_header(h, &k, &tn, &mo, w, cx))
            .child(div().mt(px(twilight_ui::nova::space(26.))).child(self.echo_stage(h, &k, &tn, &mo, cw, w, cx)));

        if h.track_count > 0 {
            page = page.child(div().mt(px(twilight_ui::nova::space(64.))).child(self.echo_figures(h, &k, &tn, &mo, cw, w, cx)));
            if let Some(shelf) = self.echo_fresh(h, &k, &tn, &mo, cw, w, cx) {
                page = page.child(div().mt(px(twilight_ui::nova::space(88.))).child(shelf));
            }
            let month = month_days(h);
            let wide = cw >= 900.;
            let gap = 64.;
            let cal_w = if wide { (cw * 0.36).clamp(300., 420.) } else { cw.min(520.) };
            let rank_w = if wide { cw - cal_w - gap } else { cw };
            let rank = self.echo_rank(h, &k, &tn, &mo, rank_w, w, cx);
            let cal = self.echo_calendar(h, &k, &tn, &mo, cal_w, &month, w, cx);
            page = page.child(if wide {
                div().mt(px(twilight_ui::nova::space(96.))).w_full().flex().gap(px(gap)).child(div().w(px(rank_w)).child(rank)).child(div().w(px(cal_w)).child(cal))
            } else {
                div().mt(px(twilight_ui::nova::space(96.))).w_full().flex().flex_col().gap(px(twilight_ui::nova::space(88.))).child(rank).child(cal)
            });
        }
        page = page.child(footer(k.mute, tn.accent));
        if mo.want.get() {
            w.request_animation_frame();
        }
        page
    }

    /// Picks the palette from the featured cover and crossfades it when the cover changes.
    fn echo_tone(&self, h: &HomeRenderCtx<'_>, k: &Kit, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Tone {
        let fallback = to_lab(twilight_ui::nova::fixed_accent(k.dark).unwrap_or(Hsla { a: 1., ..h.home_accent }));
        let plain = hue_set(&[], fallback);
        let target = match h.hero_track.and_then(|t| t.cover_url.as_deref()).filter(|s| !s.trim().is_empty()) {
            Some(url) => match cover_info(url, w, cx) {
                Ok(info) => Some((url.to_string(), hue_set(&info.hues, fallback))),
                Err(()) => None,
            },
            None => Some((String::new(), plain)),
        };
        let state = w.use_keyed_state("echo-tone", cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
        let on = mo.on;
        let (base, moving) = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if let Some((key, base)) = target
                && s.key.as_deref() != Some(key.as_str())
            {
                // Fade from wherever the colour is now, including the fallback shown while the
                // first cover decodes; early in the entrance the reveal hides that anyway.
                s.from = if on { sample(s) } else { base };
                s.to = base;
                s.key = Some(key);
                s.at = Instant::now();
            }
            if !on {
                return (s.to, false);
            }
            (sample(s), s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to)
        });
        if moving {
            mo.want.set(true);
        }
        tone(base, k.page, k.dark)
    }

    /// Registers a section's painted span and starts its timeline the first time it is seen.
    fn echo_seen(&self, key: &'static str, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> (Beat, AnyElement) {
        let (b, probe, _) = self.echo_seen_span(key, mo, false, w, cx);
        (b, probe)
    }

    /// Like `echo_seen`, also returning where the section was painted last frame. Render only
    /// sees last frame's position, so the probe itself asks for one more frame when the
    /// section lands in view after a scroll, and keeps asking while `live` and visible.
    fn echo_seen_span(&self, key: &'static str, mo: &Mo, live: bool, w: &mut Window, cx: &mut Context<Self>) -> (Beat, AnyElement, Option<(f32, f32)>) {
        let state = w.use_keyed_state(key, cx, |_, _| Seen { span: Rc::new(Cell::new(None)), at: None });
        let (span, at) = {
            let s = state.read(cx);
            (s.span.clone(), s.at)
        };
        let last = span.get();
        let t = match at {
            Some(at) => Some(at.elapsed().as_secs_f32()),
            None => match span.get() {
                Some((top, bottom)) if top < mo.vh - 110. && bottom > 0. => {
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
        let wake = mo.on && (t.is_none() || live);
        let vh = mo.vh;
        let probe = canvas(
            move |b, w, _| {
                let (top, bottom) = (b.origin.y.as_f32(), (b.origin.y + b.size.height).as_f32());
                span.set(Some((top, bottom)));
                if wake && top < vh - 110. && bottom > 0. {
                    w.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element();
        (mo.beat(t), probe, last)
    }

    // -----------------------------------------------------------------------------------------
    // Header
    // -----------------------------------------------------------------------------------------

    fn echo_header(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let en = h.locale.is_en();
        let b = mo.beat(Some(mo.enter));
        let date = date_words(h.now.date_naive(), en);
        let greet = div()
            .flex()
            .items_end()
            .gap(px(16.))
            .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).line_height(px((twilight_ui::nova::title(30.) * 4. / 3.).round())).text_color(k.ink).child(h.greeting))
            .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).mb(px(6.)).text_color(k.mute).child(date));
        let mut row = div().w_full().flex().items_center().justify_between().child(rise(greet, b.out(0.05, 0.9), 14.));
        if h.track_count > 0 {
            let (state, hv) = hover("echo-hv-shuffle-all", mo, w, cx);
            let act = self.actions.clone();
            let pill = div().on_children_prepainted(record("echo-shuffle-all")).child(
                div()
                    .id("echo-shuffle-all")
                    .role(Role::Button)
                    .aria_label(l(h.locale, "随机播放全部", "Shuffle all"))
                    .h(px(40.))
                    .pl(px(16.))
                    .pr(px(20.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .bg(mix(tn.wash, tn.accent, hv))
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::ShuffleAllTracks))
                    .child(ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(16.)).color(mix(tn.accent, tn.on_accent, hv)))
                    .child(
                        hei(14., FontWeight::BOLD)
                            .line_height(px(20.))
                            .text_color(mix(tn.accent, tn.on_accent, hv))
                            .child(l(h.locale, "随机播放全部", "Shuffle all")),
                    ),
            );
            row = row.child(rise(div().child(posed(pill, 1. + 0.03 * hv, 0., 0.)), b.out(0.2, 0.9), 14.));
        }
        row.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

    fn echo_stage(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let g = stage_geometry(cw, mo.vh);
        let m = h.m;
        let t = h.hero_track.filter(|_| h.track_count > 0 || m.active_track_id.is_some());
        let active = t.is_some_and(|t| m.active_track_id.as_deref() == Some(t.id.as_str()));
        let playing = active && m.playback.is_playing;
        let (_, probe, span) = self.echo_seen_span("echo-seen-stage", mo, playing, w, cx);
        let visible = span.is_none_or(|(_, bottom)| bottom > 0.);
        if mo.on && playing && visible {
            mo.want.set(true);
        }
        let play_k = glide("echo-play-blend", if playing { 1. } else { 0. }, 0.7, mo, w, cx);
        let b = mo.beat(Some(mo.enter));

        let duration = t.map_or(0., |t| if active && m.playback.duration_sec > 0. { m.playback.duration_sec } else { t.duration_sec });
        let position = if active {
            playhead("echo-progress", t.map_or("", |t| t.id.as_str()), m.playback.position_sec, playing, duration, mo, w, cx)
        } else {
            0.
        };
        let ratio = if duration > 0. { (position / duration).clamp(0., 1.) as f32 } else { 0. };

        let card_k = b.out(0., 0.7);
        let print = Print {
            screen: screen_fade("echo-screen", t.and_then(|t| t.cover_url.as_deref()), mo, w, cx),
            ink: tn.a,
            dark: k.dark,
            spot: t.is_none(),
            grow: b.lin(0.12, 1.6),
            swell: play_k,
            phase: flow("echo-flow", play_k, mo, w, cx),
        };        let mut el = div()
            .relative()
            .w(px(g.w))
            .h(px(g.h))
            .rounded(px(g.r))
            .overflow_hidden()
            .on_children_prepainted(record("echo-stage"))
            .child(probe)
            .children(stage_ground(&g, tn.paper, card_k, print, w, cx));

        let cover_k = b.out(0.18, 1.1);
        el = match t {
            Some(t) => el
                .child(self.echo_cover(h, tn, mo, &g, t, cover_k, w, cx))
                .child(self.echo_words(h, k, tn, mo, &g, t, active, playing, &b, w, cx))
                .child(self.echo_transport(h, k, tn, mo, &g, t, active, playing, position, duration, ratio, &b, w, cx)),
            None => el.child(self.echo_invite(h, k, tn, mo, &g, &b, w, cx)),
        };
        el.into_any_element()
    }

    /// The cover as a flat square proof. Clicking it opens the lyrics.
    fn echo_cover(&self, h: &HomeRenderCtx<'_>, tn: &Tone, mo: &Mo, g: &Stage, t: &LibraryTrackItem, k: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (x, y, s) = g.cover;
        let radius = g.cover_r();
        let (state, hv) = hover("echo-hv-cover", mo, w, cx);
        let act = self.actions.clone();
        let cover = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .size(px(s))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(tn.b)
            .flex()
            .items_center()
            .justify_center()
            // Without a cover: the deep colour and the title's first letter.
            .child(hei((s * 0.42).round(), FontWeight::BLACK).line_height(px((s * 0.46).round())).text_color(tn.on_b.opacity(0.85)).child(initial(&t.title)))
            .when_some(t.cover_url.as_deref().filter(|s| !s.trim().is_empty()), |d, src| {
                d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(hex(0x000000).opacity(0.34 * hv))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei(14., FontWeight::BOLD).text_color(hex(0xfbfbfa).opacity(hv)).child(l(h.locale, "打开歌词", "Lyrics"))),
            )
            .child(
                div()
                    .id("echo-cover")
                    .role(Role::Button)
                    .aria_label(l(h.locale, "打开歌词", "Open lyrics"))
                    .absolute()
                    .inset_0()
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenPlayingLyrics)),
            );
        let scale = (0.94 + 0.06 * k) * (1. + 0.02 * hv);
        posed(cover.opacity(k), scale, 0., 6. * (1. - k))
    }

    /// State, title, artist and format, top left of the stage.
    fn echo_words(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        g: &Stage,
        t: &LibraryTrackItem,
        active: bool,
        playing: bool,
        b: &Beat,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = h.m;
        let recent = m.recent_tracks.first().is_some_and(|r| r.id == t.id);
        let state_word = if playing {
            l(h.locale, "正在播放", "Now playing")
        } else if active {
            l(h.locale, "已暂停", "Paused")
        } else if recent {
            l(h.locale, "上次听到这里", "Last played")
        } else {
            l(h.locale, "从这一首开始", "Start here")
        };
        let mut state = div()
            .h(px(24.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.mute).child(state_word));

        // Format chips share the status line. The library badge names the file's format; the
        // decoder name is only a fallback, and lossy formats skip the decoder's sample depth.
        let format = codec_label(&t.format_badge).or_else(|| if active { codec_label(&m.playback.codec) } else { None });
        let rate = active.then_some(m.playback.sample_rate_hz).flatten().or(t.sample_rate_hz);
        let depth = active.then_some(m.playback.bit_depth).flatten().or(t.bit_depth);
        let mut chips: Vec<String> = Vec::new();
        let mut lossy = false;
        if let Some((name, is_lossy)) = format {
            chips.push(name);
            lossy = is_lossy;
        }
        if let Some(d) = depth.filter(|d| *d > 0 && !lossy) {
            chips.push(format!("{d} bit"));
        }
        if let Some(r) = rate.filter(|r| *r > 0) {
            chips.push(khz(r));
        }
        if !chips.is_empty() {
            state = state.child(div().ml(px(6.)).w(px(1.)).h(px(12.)).bg(k.hair));
        }
        for (i, c) in chips.into_iter().enumerate() {
            let ck = back(b.lin(0.75 + i as f32 * 0.07, 0.6));
            state = state.child(posed(
                div()
                    .h(px(22.))
                    .px(px(9.))
                    .rounded_full()
                    .border_1()
                    .border_color(k.ink.opacity(0.16))
                    .flex()
                    .items_center()
                    .opacity(ck.min(1.))
                    .child(mono(10.5).text_color(k.mute).child(c)),
                0.6 + 0.4 * ck,
                0.,
                0.,
            ));
        }

        let title = stage_title("echo-title", &t.title, g, k.ink);

        // Artist and album, each a link.
        let (art_state, art_hv) = hover("echo-hv-artist", mo, w, cx);
        let artist = t.artist.trim().to_string();
        let act = self.actions.clone();
        let mut meta = div().mt(px(12.)).w(px(g.tw)).flex().items_center().gap(px(10.)).overflow_hidden();
        if !artist.is_empty() {
            let name = artist.clone();
            meta = meta.child(
                div()
                    .id("echo-artist")
                    .role(Role::Link)
                    .flex_shrink_0()
                    .max_w(px(g.tw * 0.6))
                    .cursor_pointer()
                    .on_hover(track_hover(&art_state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenArtistByName(name.clone())))
                    .child(hei(17., FontWeight::MEDIUM).line_height(px(24.)).truncate().text_color(mix(k.ink.opacity(0.86), k.ink, art_hv)).child(artist))
                    .child(div().h(px(1.)).w(relative(art_hv)).bg(k.ink.opacity(0.6))),
            );
        }
        let album = t.album.trim().to_string();
        if !album.is_empty() {
            let album_id = m.albums.iter().find(|a| a.title == album).map(|a| a.id.clone());
            let (al_state, al_hv) = hover("echo-hv-album", mo, w, cx);
            let act = self.actions.clone();
            meta = meta.child(div().size(px(4.)).rounded_full().bg(tn.a).flex_shrink_0()).child(
                div()
                    .id("echo-album")
                    .role(Role::Link)
                    .min_w_0()
                    .when_some(album_id, |d, id| {
                        d.cursor_pointer()
                            .on_hover(track_hover(&al_state))
                            .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenAlbum(id.clone())))
                    })
                    .child(hei(15., FontWeight::MEDIUM).line_height(px(24.)).truncate().text_color(mix(k.mute, k.ink, al_hv)).child(album))
                    .child(div().h(px(1.)).w(relative(al_hv)).bg(k.ink.opacity(0.5))),
            );
        }

        div()
            .absolute()
            .left(px(g.tx))
            .top(px(g.ty))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .child(rise(div().child(state), b.out(0.35, 0.9), 12.))
            .child(rise(div().child(title), b.out(0.45, 1.0), 26.))
            .child(rise(div().child(meta), b.out(0.58, 1.0), 18.))
            .into_any_element()
    }

    /// Progress line and transport, bottom left of the stage.
    fn echo_transport(
        &self,
        h: &HomeRenderCtx<'_>,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        g: &Stage,
        t: &LibraryTrackItem,
        active: bool,
        playing: bool,
        position: f64,
        duration: f64,
        ratio: f32,
        b: &Beat,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // ---- progress
        let (bar_state, bar_hv) = hover("echo-hv-seek", mo, w, cx);
        let bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let thick = 3. + 2. * bar_hv;
        let line_k = b.out(0.7, 1.1);
        let bar = {
            let bb = bar_bounds.clone();
            let act = self.actions.clone();
            div()
                .id("echo-seek")
                .role(Role::Slider)
                .aria_label(l(h.locale, "播放进度", "Playback position"))
                .relative()
                .flex_1()
                .h(px(22.))
                .when(active, |d| {
                    d.cursor_pointer().on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, _| {
                        if let Some(b) = bb.get() {
                            let r = ((ev.position.x - b.origin.x) / b.size.width).clamp(0., 1.);
                            act.dispatch(&LocalPagesAction::SeekPlaybackRatio(r as f64));
                        }
                    })
                })
                .on_hover(track_hover(&bar_state))
                .child({
                    let bb = bar_bounds.clone();
                    canvas(move |b, _, _| bb.set(Some(b)), |_, _, _, _| {}).absolute().inset_0()
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(11. - thick / 2.))
                        .h(px(thick))
                        .w(relative(line_k))
                        .rounded_full()
                        .bg(k.ink.opacity(0.1))
                        .child(div().h_full().w(relative(ratio)).rounded_full().bg(tn.a)),
                )
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(relative(ratio * line_k))
                            .top(px(11. - 7.))
                            .ml(px(-7.))
                            .size(px(14.))
                            .rounded_full()
                            .bg(tn.a)
                            .opacity(bar_hv),
                    )
                })
        };
        let time = |s: f64, c: Hsla| figure(12., FontWeight::MEDIUM).text_color(c).child(clock_text(s));
        let progress = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(time(position, k.ink))
            .child(bar)
            .child(time(duration, k.mute));

        // ---- buttons
        let (play_state, play_hv) = hover("echo-hv-play", mo, w, cx);
        let id = t.id.clone();
        let act = self.actions.clone();
        let play_label = if playing {
            l(h.locale, "暂停", "Pause")
        } else if active {
            l(h.locale, "继续播放", "Resume")
        } else {
            l(h.locale, "播放", "Play")
        };
        let play = div().on_children_prepainted(record("echo-play")).child(posed(
            div()
                .id("echo-play")
                .role(Role::Button)
                .aria_label(play_label)
                .size(px(60.))
                .rounded_full()
                .bg(mix(tn.a, tn.b, play_hv))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(track_hover(&play_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::TogglePlayPauseHero(id.clone())))
                .child(
                    div().when(!playing, |d| d.ml(px(3.))).child(
                        ThemeIcon::new(if playing { ThemeIconSlot::PlaybackPause } else { ThemeIconSlot::PlaybackPlay })
                            .size(px(22.))
                            .color(mix(tn.on_a, tn.on_b, play_hv)),
                    ),
                ),
            1. + 0.06 * play_hv,
            0.,
            0.,
        ));
        let mut row = div().flex().items_center().gap(px(12.)).child(play);
        let ghost = |key: &'static str, slot: ThemeIconSlot, icon: Hsla, aria: &'static str, action: LocalPagesAction, w: &mut Window, cx: &mut Context<Self>| {
            let (state, hv) = hover(format!("echo-hv-{key}"), mo, w, cx);
            let act = self.actions.clone();
            div()
                .id(key)
                .role(Role::Button)
                .aria_label(aria)
                .size(px(44.))
                .rounded_full()
                .border_1()
                .border_color(k.ink.opacity(0.14 + 0.16 * hv))
                .bg(k.ink.opacity(0.05 * hv))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(move |_, _, _| act.dispatch(&action))
                .child(ThemeIcon::new(slot).size(px(16.)).color(icon))
        };
        if active {
            row = row
                .child(div().w(px(4.)))
                .child(ghost("echo-prev", ThemeIconSlot::PlaybackPrevious, k.ink, l(h.locale, "上一首", "Previous"), LocalPagesAction::StepPlayback(-1), w, cx))
                .child(ghost("echo-next", ThemeIconSlot::PlaybackNext, k.ink, l(h.locale, "下一首", "Next"), LocalPagesAction::StepPlayback(1), w, cx));
            let fav = h.m.playback.is_favorite;
            row = row.child(div().flex_1()).child(ghost(
                "echo-favorite",
                if fav { ThemeIconSlot::PlaybackFavoriteActive } else { ThemeIconSlot::PlaybackFavorite },
                if fav { tn.accent } else { k.ink },
                if fav { l(h.locale, "取消喜欢", "Remove from favourites") } else { l(h.locale, "喜欢", "Add to favourites") },
                LocalPagesAction::TogglePlaybackFavorite(Some(t.id.clone())),
                w,
                cx,
            ));
        } else {
            row = row.child(div().ml(px(6.)).child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(if duration > 0. {
                format!("{} · {}", l(h.locale, "全长", "Length"), clock_text(duration))
            } else {
                String::new()
            })));
        }

        div()
            .absolute()
            .left(px(g.tx))
            .bottom(px(g.pad))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(rise(div().w_full().child(progress), b.out(0.7, 1.0), 14.))
            .child(rise(div().w_full().child(row), b.out(0.82, 1.0), 18.))
            .into_any_element()
    }

    /// Stage copy when there is nothing to feature yet.
    fn echo_invite(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, g: &Stage, b: &Beat, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let import = h.track_count == 0;
        let (title, body, cta) = if import {
            (
                l(h.locale, "让音乐在这里回响", "Let your music echo here"),
                l(h.locale, "添加一个本地音乐文件夹。曲库、常听与每天的足迹，会在这里慢慢浮现。", "Add a local music folder. Your library, favourites and listening days will gather here."),
                l(h.locale, "添加音乐文件夹", "Add a music folder"),
            )
        } else {
            (
                l(h.locale, "挑一首，开始今天", "Pick a song to begin"),
                l(h.locale, "曲库已经就绪。随机播放一首，让它从这里开始。", "Your library is ready. Shuffle it and start from here."),
                l(h.locale, "随机播放", "Shuffle"),
            )
        };
        let (state, hv) = hover("echo-hv-invite", mo, w, cx);
        let act = self.actions.clone();
        let fg = mix(tn.on_a, tn.on_b, hv);
        let button = div().on_children_prepainted(record("echo-invite")).child(posed(
            div()
                .id("echo-invite")
                .role(Role::Button)
                .aria_label(cta)
                .h(px(52.))
                .px(px(26.))
                .rounded_full()
                .bg(mix(tn.a, tn.b, hv))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(move |_, _, _| {
                    act.dispatch(if import { &LocalPagesAction::OpenImportSettings } else { &LocalPagesAction::ShuffleAllTracks })
                })
                .child(ThemeIcon::new(if import { ThemeIconSlot::LibraryAdd } else { ThemeIconSlot::PlaybackShuffle }).size(px(18.)).color(fg))
                .child(hei(15., FontWeight::BOLD).line_height(px(20.)).text_color(fg).child(cta)),
            1. + 0.04 * hv,
            0.,
            0.,
        ));
        let ts = headline_size(title, g.tw, &[46., 40., 34., 28.]);
        div()
            .absolute()
            .left(px(g.tx))
            .top(px(g.ty))
            .bottom(px(g.pad))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(rise(hei(ts, FontWeight::BOLD).line_height(px((ts * 1.2).round())).text_color(k.ink).child(title), b.out(0.4, 1.0), 24.))
                    .child(rise(hei(16., FontWeight::MEDIUM).mt(px(16.)).max_w(px(420.)).line_height(px(26.)).text_color(k.mute).child(body), b.out(0.52, 1.0), 18.)),
            )
            .child(rise(div().flex().child(button), b.out(0.66, 1.0), 16.))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Figures
    // -----------------------------------------------------------------------------------------

    fn echo_figures(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (b, probe) = self.echo_seen("echo-seen-figures", mo, w, cx);
        let heard_min = h.m.home_shelves.days.values().filter(|s| **s > 0.).sum::<f64>() / 60.;
        let streak = listening_streak(h) as f64;
        // (key, label, value, unit, how to print, route)
        enum Show {
            Count,
            Hours,
        }
        let (heard_unit, heard_show) =
            if heard_min < 60. { (l(h.locale, "分钟", "min"), Show::Count) } else { (l(h.locale, "小时", "hours"), Show::Hours) };
        let mut items: Vec<(&'static str, &'static str, f64, &'static str, Show, &'static str)> = vec![
            ("songs", l(h.locale, "曲库", "Library"), h.track_count as f64, l(h.locale, "首", "songs"), Show::Count, "allSongs"),
            ("length", l(h.locale, "总时长", "Length"), h.total_minutes as f64, l(h.locale, "小时", "hours"), Show::Hours, "allSongs"),
            ("heard", l(h.locale, "累计聆听", "Listened"), heard_min, heard_unit, heard_show, "analytics"),
            ("streak", l(h.locale, "连续聆听", "Streak"), streak, l(h.locale, "天", "days"), Show::Count, "recent"),
        ];
        if h.album_count > 0 && h.artist_count > 0 {
            items.insert(1, ("albums", l(h.locale, "专辑", "Albums"), h.album_count as f64, l(h.locale, "张", "albums"), Show::Count, "albums"));
            items.insert(2, ("artists", l(h.locale, "艺术家", "Artists"), h.artist_count as f64, l(h.locale, "位", "artists"), Show::Count, "artists"));
            items.truncate(4);
        }
        let set = tn.set();
        let cols = if cw >= 760. { items.len().min(4) } else { 2 };
        let col_w = (cw / cols as f32).floor();
        let size = twilight_ui::nova::title(if cols >= 4 { (col_w * 0.24).clamp(40., 56.) } else { 42. }).min(col_w * 0.3);
        let mut grid = div().relative().w_full().flex().flex_wrap().on_children_prepainted(record("echo-figures")).child(probe);
        for (i, (key, label, value, unit, show, route)) in items.into_iter().enumerate() {
            let (state, hv) = hover(format!("echo-hv-fig-{key}"), mo, w, cx);
            let ck = b.out(0.1 + i as f32 * 0.08, 1.6);
            let shown = b.out(0.05 + i as f32 * 0.08, 0.8);
            let gk = back(b.lin(0.12 + i as f32 * 0.08, 0.7));
            let v = value * ck as f64;
            let text = match show {
                Show::Count => grouped(v.round() as u64),
                Show::Hours => hours_text(v),
            };
            let mark = set[i % 3].0;
            let act = self.actions.clone();
            let first_in_row = i % cols == 0;
            let cell = div()
                .id(SharedString::from(format!("echo-fig-{key}")))
                .role(Role::Link)
                .aria_label(label)
                .relative()
                .w(px(col_w))
                .when(i >= cols, |d| d.mt(px(28.)))
                .pl(px(if first_in_row { 0. } else { 28. }))
                .pr(px(16.))
                .py(px(4.))
                .flex()
                .flex_col()
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute(route)))
                .when(!first_in_row, |d| d.child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(1.)).bg(k.hair)))
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(posed(glyph(i, mark, 12.), gk.max(0.01) * (1. + 0.25 * hv), 0., 0.))
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(mix(k.mute, k.ink, hv)).child(label))
                        .child(posed(arrow(k.ink.opacity(hv), 1.4).w(px(14.)).h(px(9.)), 1., -6. + 6. * hv, 0.)),
                )
                .child(
                    div()
                        .mt(px(14.))
                        .flex()
                        .items_end()
                        .gap(px(6.))
                        .child(figure(size, FontWeight::SEMIBOLD).line_height(px(size.round())).text_color(mix(k.ink, tn.accent, hv)).child(text))
                        .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).mb(px(2.)).text_color(k.mute).child(unit)),
                );
            grid = grid.child(rise(cell, shown, 22.));
        }
        grid.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Section heading
    // -----------------------------------------------------------------------------------------

    fn echo_heading(
        &self,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        b: &Beat,
        mark: (usize, Hsla),
        title: &'static str,
        aside: Option<String>,
        link: Option<(&'static str, &'static str)>,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dk = back(b.lin(0.0, 0.7));
        let mut left = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(posed(glyph(mark.0, mark.1, 14.), dk.max(0.01), 0., 0.))
            .child(hei(twilight_ui::nova::title(22.), FontWeight::BOLD).line_height(px((twilight_ui::nova::title(22.) * 30. / 22.).round())).text_color(k.ink).child(title));
        if let Some(aside) = aside {
            left = left.child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(k.mute).child(aside));
        }
        let mut row = div().w_full().flex().items_center().justify_between().child(rise(left, b.out(0.0, 0.9), 14.));
        if let Some((label, route)) = link {
            let (state, hv) = hover(format!("echo-hv-link-{key}"), mo, w, cx);
            let act = self.actions.clone();
            row = row.child(rise(
                div()
                    .id(SharedString::from(format!("echo-link-{key}")))
                    .role(Role::Link)
                    .aria_label(label)
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute(route)))
                    .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(mix(k.mute, tn.accent, hv)).child(label))
                    .child(posed(arrow(mix(k.mute, tn.accent, hv), 1.4).w(px(16.)).h(px(10.)), 1., 4. * hv, 0.)),
                b.out(0.1, 0.9),
                14.,
            ));
        }
        row.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // New arrivals: sleeves with records that slide out
    // -----------------------------------------------------------------------------------------

    fn echo_fresh(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = h.m;
        let source = if m.added_tracks.is_empty() { &m.recent_tracks } else { &m.added_tracks };
        if source.is_empty() {
            return None;
        }
        let (b, probe) = self.echo_seen("echo-seen-fresh", mo, w, cx);
        let gap = 32.;
        let target = twilight_ui::nova::tile(if cw >= 900. { 156. } else { 136. });
        let n = (((cw + gap) / (target + gap)).floor() as usize).clamp(2, 8).min(source.len());
        let cols = (((cw + gap) / (target + gap)).floor() as usize).clamp(2, 8);
        let side = ((cw - gap * (cols - 1) as f32) / cols as f32).floor();
        let revision = m.home_shelves.library_revision;
        let set = tn.set();
        let mut row = div().mt(px(26.)).w_full().flex().gap(px(gap)).on_children_prepainted(record("echo-fresh"));
        let hovers: Vec<(Entity<Hover>, f32)> = (0..n).map(|i| hover(format!("echo-hv-fresh-{i}"), mo, w, cx)).collect();
        // Accordion: the hovered sleeve steps left, its neighbours make room on both sides and
        // the record slides out to the right into the space that opens up.
        let open = side * 0.17;
        for (i, t) in source.iter().take(n).enumerate() {
            let (state, hv) = hovers[i].clone();
            let push: f32 = hovers
                .iter()
                .enumerate()
                .map(|(j, (_, v))| if j < i { open * v } else if j > i { -open * v } else { -open * v })
                .sum();
            let rk = b.out(0.15 + i as f32 * 0.07, 1.0);
            // On entrance each record peeks out once, in a wave.
            let peek = {
                let x = b.lin(0.55 + i as f32 * 0.09, 1.1);
                (x * PI).sin().max(0.) * 0.2
            };
            let slide = (2. * open * hv).max(side * peek);
            let is_current = m.active_track_id.as_deref() == Some(t.id.as_str());
            let vinyl = vinyl(t.cover_url.as_deref(), side, is_current && m.playback.is_playing, mo);
            let (fill, on) = set[i % 3];
            let shape = set[(i + 1) % 3].0;
            let sleeve = div()
                .absolute()
                .left_0()
                .top_0()
                .size(px(side))
                .rounded(twilight_ui::nova::rad(10.))
                .overflow_hidden()
                .bg(fill)
                // Without a cover: a flat composition in the stage colours, a shape and the
                // title's first letter.
                .child(glyph(i + 1, shape, (side * 0.62).round()).absolute().right(px(-side * 0.06)).bottom(px(-side * 0.06)))
                .child(
                    hei((side * 0.3).round(), FontWeight::BLACK)
                        .absolute()
                        .left(px(14.))
                        .top(px(10.))
                        .line_height(px((side * 0.34).round()))
                        .text_color(on.opacity(0.9))
                        .child(initial(&t.title)),
                )
                .when_some(t.cover_url.as_deref().filter(|s| !s.trim().is_empty()), |d, src| {
                    d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(twilight_ui::nova::rad(10.)).object_fit(ObjectFit::Cover))
                })
                .child(
                    div()
                        .absolute()
                        .left(px(12.))
                        .bottom(px(12.))
                        .size(px(40.))
                        .rounded_full()
                        .bg(tn.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(hv)
                        .child(
                            div().ml(px(2.)).child(
                                ThemeIcon::new(if is_current && m.playback.is_playing { ThemeIconSlot::PlaybackPause } else { ThemeIconSlot::PlaybackPlay })
                                    .size(px(16.))
                                    .color(tn.on_accent),
                            ),
                        ),
                );
            let art = div()
                .relative()
                .size(px(side))
                .child(posed(vinyl, 1., slide, 0.))
                .child(posed(sleeve, 1., 0., -4. * hv));
            let caption = div()
                .mt(px(14.))
                .w(px(side))
                .flex()
                .flex_col()
                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(if is_current { tn.accent } else { k.ink }).child(roll(SharedString::from(format!("echo-roll-fresh-title-{i}")), t.title.clone(), &state, hv, mo, w, cx)))
                .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).text_color(k.mute).child(roll(SharedString::from(format!("echo-roll-fresh-artist-{i}")), t.artist.clone(), &state, hv, mo, w, cx)));
            let act = self.actions.clone();
            let id = t.id.clone();
            let tile = div()
                .id(SharedString::from(format!("echo-fresh-{}", t.id)))
                .role(Role::Button)
                .aria_label(format!("{} · {}", t.title, t.artist))
                .relative()
                .w(px(side))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfQueue { album: None, track: Some(id.clone()), revision }))
                .on_mouse_down(MouseButton::Right, self.actions.track_context_handler(t.id.clone(), None))
                .child(self.home_track_marker(&t.id))
                .child(art)
                .child(caption);
            row = row.child(posed(tile.opacity(rk), 1., push, 30. * (1. - rk)));
        }
        let count = source.len();
        let aside = (count > n).then(|| if h.locale.is_en() { format!("{count} new") } else { format!("{count} 首") });
        let head = self.echo_heading(
            k,
            tn,
            mo,
            &b,
            (0, tn.a),
            l(h.locale, "新近入库", "Just added"),
            aside,
            Some((l(h.locale, "全部歌曲", "All songs"), "allSongs")),
            "fresh",
            w,
            cx,
        );
        Some(div().relative().child(probe).child(head).child(row).into_any_element())
    }

    // -----------------------------------------------------------------------------------------
    // On repeat: a ring chart and its list
    // -----------------------------------------------------------------------------------------

    fn echo_rank(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, width: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let m = h.m;
        let en = h.locale.is_en();
        let (b, probe) = self.echo_seen("echo-seen-rank", mo, w, cx);
        let rows: Vec<&HomeRank> = m.home_shelves.rank.iter().filter(|r| r.seconds > 0.).take(5).collect();
        let total: f64 = rows.iter().map(|r| r.seconds).sum();
        let head = self.echo_heading(
            k,
            tn,
            mo,
            &b,
            (1, tn.b),
            l(h.locale, "常听", "On repeat"),
            (!rows.is_empty()).then(|| duration_words(total / 60., en)),
            Some((l(h.locale, "听歌统计", "Listening stats"), "analytics")),
            "rank",
            w,
            cx,
        );
        if rows.is_empty() {
            let (state, hv) = hover("echo-hv-rank-empty", mo, w, cx);
            let act = self.actions.clone();
            let body = div()
                .mt(px(26.))
                .h(px(220.))
                .rounded(twilight_ui::nova::rad(24.))
                .bg(k.faint)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .child(dots_mark(tn.accent, 56.))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(h.locale, "多听几首，这里会记下你最常听的歌", "Play a few songs and your favourites will gather here")))
                .child(
                    div()
                        .id("echo-rank-shuffle")
                        .role(Role::Button)
                        .h(px(36.))
                        .px(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .bg(mix(tn.wash, tn.accent, hv))
                        .on_hover(track_hover(&state))
                        .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::ShuffleAllTracks))
                        .child(hei(13., FontWeight::BOLD).text_color(mix(tn.accent, tn.on_accent, hv)).child(l(h.locale, "随机播放", "Shuffle"))),
                );
            return div().relative().child(probe).child(head).child(rise(body, b.out(0.15, 1.0), 20.)).into_any_element();
        }

        let max = rows.iter().map(|r| r.seconds).fold(0_f64, f64::max).max(1.);
        let mut hvs = Vec::with_capacity(rows.len());
        let mut states = Vec::with_capacity(rows.len());
        for i in 0..rows.len() {
            let (s, v) = hover(format!("echo-hv-rank-{i}"), mo, w, cx);
            states.push(s);
            hvs.push(v);
        }
        let focus_any = hvs.iter().copied().fold(0., f32::max);
        let focus = hvs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).filter(|(_, v)| **v > 0.5).map(|(i, _)| i).unwrap_or(0);
        // One colour per row, shared by its arc and its list marker.
        let hues = [tn.a, tn.b, mix(tn.c, tn.a, 0.25), tn.a.opacity(0.5), tn.b.opacity(0.5)];

        // ---- the chart
        let chart_on = width >= 440.;
        let s = (width * 0.4).clamp(170., 232.).floor();
        let chart = chart_on.then(|| {
            let stroke = (s * 0.05).round();
            let step = stroke + (s * 0.028).round();
            let arcs: Vec<(f32, f32, f32)> = rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let grow = b.out(0.25 + i as f32 * 0.1, 1.5);
                    let frac = (r.seconds / max) as f32 * grow;
                    let emphasis = 1. - 0.7 * focus_any * (1. - hvs[i]);
                    (s / 2. - stroke / 2. - 2. - step * i as f32, frac, emphasis)
                })
                .collect();
            let track = k.faint;
            let paint = canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    if !w.content_mask().bounds.intersects(&bounds) {
                        return;
                    }
                    let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                    let c = (s / 2., s / 2.);
                    let a0 = -PI / 2.;
                    let span = TAU * 0.82;
                    for (i, (r, frac, emph)) in arcs.iter().enumerate() {
                        let end = a0 + span;
                        stroke_line(w, o, &arc_pts(c.0, c.1, *r, a0, end), false, stroke, track);
                        dot(w, o, (c.0 + r * a0.cos(), c.1 + r * a0.sin()), stroke / 2., track);
                        dot(w, o, (c.0 + r * end.cos(), c.1 + r * end.sin()), stroke / 2., track);
                        if *frac > 0.003 {
                            let base = hues[i.min(4)];
                            let color = base.opacity(base.a * emph);
                            let a1 = a0 + span * frac;
                            stroke_line(w, o, &arc_pts(c.0, c.1, *r, a0, a1), false, stroke, color);
                            dot(w, o, (c.0 + r * a0.cos(), c.1 + r * a0.sin()), stroke / 2., color);
                            dot(w, o, (c.0 + r * a1.cos(), c.1 + r * a1.sin()), stroke / 2., color);
                        }
                    }
                },
            )
            .absolute()
            .inset_0();
            let fr = rows[focus];
            let minutes = fr.seconds / 60.;
            let (v, unit) = if minutes < 60. {
                (format!("{}", minutes.round() as u64), l(h.locale, "分钟", "min"))
            } else {
                (format!("{:.1}", minutes / 60.), l(h.locale, "小时", "hours"))
            };
            let inner = s - 2. * (rows.len() as f32 * step + 4.);
            div()
                .relative()
                .size(px(s))
                .flex_shrink_0()
                .child(paint)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .when(inner >= 44., |d| {
                            d.child(figure((inner * 0.36).clamp(16., 28.), FontWeight::BOLD).text_color(k.ink).child(v))
                                .child(hei(11., FontWeight::MEDIUM).line_height(px(14.)).text_color(k.mute).child(unit))
                        }),
                )
        });

        // ---- the list
        let mut list = div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).on_children_prepainted(record("echo-rank"));
        for (i, r) in rows.iter().enumerate() {
            let hv = hvs[i];
            let rk = b.out(0.3 + i as f32 * 0.07, 1.0);
            let action = r.track_id.as_ref().map(|id| {
                if r.remote {
                    LocalPagesAction::Analytics(AnalyticsAction::PlayTrack(r.key.clone()))
                } else {
                    LocalPagesAction::HomeShelfQueue { album: None, track: Some(id.clone()), revision: m.home_shelves.library_revision }
                }
            });
            let current = r.track_id.is_some() && r.track_id.as_deref() == m.active_track_id.as_deref();
            let cover = div()
                .relative()
                .size(px(40.))
                .flex_shrink_0()
                .rounded(twilight_ui::nova::rad(8.))
                .overflow_hidden()
                .bg(mix(tn.wash, k.page, 0.))
                .child(div().absolute().inset_0().flex().items_center().justify_center().child(hei(16., FontWeight::BOLD).text_color(tn.accent).child(initial(&r.title))))
                .when_some(r.cover.as_deref().filter(|s| !s.trim().is_empty()), |d, src| {
                    d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(twilight_ui::nova::rad(8.)).object_fit(ObjectFit::Cover))
                });
            let pill = div().w(px(4.)).h(px(20. + 8. * hv)).rounded_full().flex_shrink_0().bg(hues[i.min(4)]);
            let index = div()
                .relative()
                .w(px(26.))
                .flex_shrink_0()
                .h(px(20.))
                .child(figure(13., FontWeight::SEMIBOLD).absolute().left_0().top(px(2.)).text_color(mix(k.mute, tn.accent, hv)).opacity(1. - hv).child(format!("{:02}", i + 1)))
                .child(div().absolute().left_0().top(px(2.)).opacity(hv).child(ThemeIcon::new(ThemeIconSlot::PlaybackPlay).size(px(14.)).color(tn.accent)));
            let row = div()
                .id(SharedString::from(format!("echo-rank-{i}")))
                .role(Role::Button)
                .aria_label(format!("{} · {}", r.title, r.artist))
                .relative()
                .h(px(58.))
                .px(px(12.))
                .rounded(twilight_ui::nova::rad(14.))
                .flex()
                .items_center()
                .gap(px(12.))
                .bg(tn.wash.opacity(hv))
                .on_hover(track_hover(&states[i]))
                .when_some(action, |d, action| {
                    let act = self.actions.clone();
                    d.cursor_pointer().on_click(move |_, _, _| act.dispatch(&action))
                })
                .when_some(r.track_id.clone().filter(|_| !r.remote), |d, id| d.on_mouse_down(MouseButton::Right, self.actions.track_context_handler(id, None)))
                .when_some(r.track_id.as_deref().filter(|_| !r.remote), |d, id| d.child(self.home_track_marker(id)))
                .child(pill)
                .child(index)
                .child(cover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(if current { tn.accent } else { k.ink }).child(roll(SharedString::from(format!("echo-roll-rank-title-{i}")), r.title.clone(), &states[i], hv, mo, w, cx)))
                        .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).text_color(k.mute).child(roll(SharedString::from(format!("echo-roll-rank-artist-{i}")), r.artist.clone(), &states[i], hv, mo, w, cx))),
                )
                .child(figure(12.5, FontWeight::MEDIUM).flex_shrink_0().text_color(mix(k.mute, k.ink, hv)).child(duration_words(r.seconds / 60., en)));
            list = list.child(rise(row, rk, 16.));
        }

        let body = match chart {
            Some(chart) => div()
                .mt(px(26.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(28.))
                .child(posed(chart.opacity(b.out(0.15, 0.8)), 0.9 + 0.1 * b.out(0.15, 1.2), 0., 0.))
                .child(list),
            None => div().mt(px(20.)).w_full().flex().child(list),
        };
        div().relative().child(probe).child(head).child(body).into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // This month: a dot calendar
    // -----------------------------------------------------------------------------------------

    fn echo_calendar(&self, h: &HomeRenderCtx<'_>, k: &Kit, tn: &Tone, mo: &Mo, width: f32, month: &Month, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let en = h.locale.is_en();
        let (b, probe) = self.echo_seen("echo-seen-month", mo, w, cx);
        let total: f64 = month.secs.iter().sum();
        let head = self.echo_heading(
            k,
            tn,
            mo,
            &b,
            (2, mix(tn.c, tn.a, 0.25)),
            l(h.locale, "本月足迹", "This month"),
            (total > 0.).then(|| duration_words(total / 60., en)),
            Some((l(h.locale, "最近播放", "Recently played"), "recent")),
            "month",
            w,
            cx,
        );

        let cell = (width / 7.).min(48.).floor();
        let grid_w = cell * 7.;
        let offset = month.first.weekday().num_days_from_sunday() as usize;
        let days = month.secs.len();
        let rows = (offset + days).div_ceil(7);
        let max = month.secs.iter().copied().fold(0_f64, f64::max).max(1.);
        let hover_state = w.use_keyed_state("echo-month-hover", cx, |_, _| Rc::new(Cell::new(None::<usize>)));
        let hovered = hover_state.read(cx).get();

        // Weekday letters.
        let mut letters = div().flex().w(px(grid_w));
        for i in 0..7 {
            let s = if en { ["S", "M", "T", "W", "T", "F", "S"][i] } else { ["日", "一", "二", "三", "四", "五", "六"][i] };
            letters = letters.child(div().w(px(cell)).flex().justify_center().child(hei(12., FontWeight::MEDIUM).line_height(px(18.)).text_color(k.mute).child(s)));
        }

        let rmax = cell * 0.36;
        let rmin = cell * 0.1;
        // Quiet days take the light colour, long ones the deep one.
        let (light, mid, deep) = (mix(tn.c, tn.a, 0.25), tn.a, tn.b);
        let heat = move |f: f32| if f < 0.5 { mix(light, mid, f * 2.) } else { mix(mid, deep, (f - 0.5) * 2.) };
        let mut dots: Vec<((f32, f32), f32, Hsla, Option<Hsla>)> = Vec::with_capacity(days);
        for d in 0..days {
            let pos = offset + d;
            let (col, row) = ((pos % 7) as f32, (pos / 7) as f32);
            let c = (col * cell + cell / 2., row * cell + cell / 2.);
            let pk = back(b.lin(0.2 + (col + row) * 0.045, 0.7));
            let day = d as u32 + 1;
            let secs = month.secs[d];
            let lift = if hovered == Some(d) { 1.22 } else { 1. };
            let (r, color) = if day > month.today {
                (2., k.ink.opacity(0.1))
            } else if secs <= 0. {
                (2.6, k.ink.opacity(0.2))
            } else {
                let f = (secs / max).sqrt() as f32;
                (rmin + (rmax - rmin) * f, heat(f))
            };
            let ring = (day == month.today).then_some(tn.b);
            dots.push((c, r * pk * lift, color, ring.map(|c| c.opacity(pk.min(1.)))));
        }
        let ring_r = rmax + 4.;
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                if !w.content_mask().bounds.intersects(&bounds.dilate(px(ring_r + 1.))) {
                    return;
                }
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                for (c, r, color, ring) in &dots {
                    if let Some(ring) = ring {
                        stroke_line(w, o, &circle_pts(c.0, c.1, ring_r, 64), true, 1.5, *ring);
                    }
                    dot(w, o, *c, *r, *color);
                }
            },
        )
        .absolute()
        .inset_0();

        let grid_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let pick = {
            let gb = grid_bounds.clone();
            let hs = hover_state.clone();
            move |ev: &MouseMoveEvent, w: &mut Window, cx: &mut App| {
                let Some(b) = gb.get() else { return };
                let x = (ev.position.x - b.origin.x).as_f32();
                let y = (ev.position.y - b.origin.y).as_f32();
                let next = if x >= 0. && y >= 0. && x < b.size.width.as_f32() && y < b.size.height.as_f32() {
                    let pos = (y / cell) as usize * 7 + (x / cell) as usize;
                    (pos >= offset && pos - offset < days).then(|| pos - offset)
                } else {
                    None
                };
                let cell_state = hs.read(cx).clone();
                if cell_state.get() != next {
                    cell_state.set(next);
                    w.refresh();
                }
            }
        };
        let leave = {
            let hs = hover_state.clone();
            move |over: &bool, w: &mut Window, cx: &mut App| {
                if !*over {
                    hs.read(cx).set(None);
                    w.refresh();
                }
            }
        };
        let grid = div()
            .id("echo-month-grid")
            .relative()
            .w(px(grid_w))
            .h(px(cell * rows as f32))
            .on_mouse_move(pick)
            .on_hover(leave)
            .child({
                let gb = grid_bounds.clone();
                canvas(move |b, _, _| gb.set(Some(b)), |_, _, _, _| {}).absolute().inset_0()
            })
            .child(paint);

        // Caption: the hovered day, or the month's best day.
        let best = month.secs.iter().enumerate().filter(|(_, s)| **s > 0.).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i);
        let date_of = |d: usize| month.first.with_day(d as u32 + 1).unwrap_or(month.first);
        let caption = match hovered {
            Some(d) => {
                let secs = month.secs[d];
                let words = if d as u32 + 1 > month.today {
                    l(h.locale, "还没到来", "Still ahead").to_string()
                } else if secs > 0. {
                    duration_words(secs / 60., en)
                } else {
                    l(h.locale, "安静的一天", "A quiet day").to_string()
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(hei(13., FontWeight::BOLD).line_height(px(20.)).text_color(tn.accent).child(date_words(date_of(d), en)))
                    .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.ink).child(words))
            }
            None => match best {
                Some(d) => div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.mute).child(l(h.locale, "听得最久的一天", "Longest day")))
                    .child(hei(13., FontWeight::BOLD).line_height(px(20.)).text_color(k.ink).child(format!(
                        "{} · {}",
                        date_words(date_of(d), en),
                        duration_words(month.secs[d] / 60., en)
                    ))),
                None => div().child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.mute).child(l(h.locale, "这个月还没有听歌记录", "No listening yet this month"))),
            },
        };

        let body = div()
            .mt(px(26.))
            .flex()
            .flex_col()
            .child(rise(letters, b.out(0.1, 0.8), 10.))
            .child(div().mt(px(8.)).on_children_prepainted(record("echo-month")).child(grid))
            .child(rise(div().mt(px(18.)).h(px(20.)).child(caption), b.out(0.6, 0.9), 10.));
        div().relative().child(probe).child(head).child(body).into_any_element()
    }
}

/// The sign-off: the dots mark over the wordmark, both printed in the same screen.
pub(in crate::local_pages) fn footer(mute: Hsla, accent: Hsla) -> AnyElement {
    div()
        .mt(px(twilight_ui::nova::space(112.)))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.))
        .child(dots_mark(accent, 22.))
        .child(wordmark(mute, accent, 20.))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_stay_out_of_rounded_corners_only() {
        // Mid-edge dots may bleed; the card clips them like a trimmed print.
        assert!(clear_of_corners(50., 0., 4., 100., 60., 12.));
        assert!(clear_of_corners(100., 30., 4., 100., 60., 12.));
        // Right in a corner they would poke past the curve.
        assert!(!clear_of_corners(1., 1., 3., 100., 60., 12.));
        assert!(!clear_of_corners(99., 59., 3., 100., 60., 12.));
        assert!(clear_of_corners(8., 8., 2., 100., 60., 12.));
    }

    #[test]
    fn the_echo_runs_under_the_cover_and_clear_of_the_words() {
        for (cw, vh) in [(380., 700.), (560., 760.), (719., 900.), (720., 600.), (900., 727.), (1141., 727.), (1700., 1200.)] {
            let g = stage_geometry(cw, vh);
            let (x, y, s) = g.cover;
            let shown = (x - g.echo) / s;
            assert!((0.55..=0.72).contains(&shown), "{cw}: {shown} of the echo in view");
            let cut = ((x - g.echo) / g.pitch()).fract();
            assert!((0.3..=0.8).contains(&cut), "{cw}: the cover's edge cuts through a column, at {cut}");
            assert!(x + s <= cw && y + s <= g.h, "{cw}: cover inside the card");
            assert!((7.5..=10.5).contains(&g.pitch()), "{cw}: pitch {}", g.pitch());
            if g.stacked {
                assert!(g.ty > y + s, "{cw}: words below the pair");
            } else {
                assert!(g.from >= g.tx + g.tw, "{cw}: echo clear of the words");
                assert!(g.ink_fade(x - 1.) > 0.99, "{cw}: echo full next to the cover");
            }
            assert!(g.ink_fade(g.from) < 0.01);
        }
    }

    #[test]
    fn only_dots_wholly_under_the_cover_are_skipped() {
        let g = stage_geometry(1141., 727.);
        let (x, y, s) = g.cover;
        assert!(g.under_cover(x + s * 0.5, y + s * 0.5, 4.));
        // Straddling the cover's edge: half of it shows.
        assert!(!g.under_cover(x, y + s * 0.5, 4.));
        // Inside the square but out past the rounded corner.
        assert!(!g.under_cover(x + 4., y + 4., 3.));
    }

    #[test]
    fn screens_print_the_full_range_whatever_the_cover() {
        // 8×8 BGRA: left half near-black, right half near-white, both muted.
        let px: Vec<u8> = (0..64).flat_map(|i| if i % 8 < 4 { [40, 40, 44, 255] } else { [210, 214, 214, 255] }).collect();
        let s = screen_of(&px, 8, 8).unwrap();
        assert!(s.at(0.1, 0.5, false) > 0.95, "dark side prints solid");
        assert!(s.at(0.9, 0.5, false) < 0.05, "light side stays paper");
        // On dark paper the cover prints its light tones instead.
        assert!(s.at(0.9, 0.5, true) > 0.95);
        // A flat cover prints an even mid tone, not noise stretched to full range.
        let flat: Vec<u8> = (0..64).flat_map(|i| [120 + (i % 3) as u8, 120, 120, 255]).collect();
        let f = screen_of(&flat, 8, 8).unwrap();
        assert!((f.at(0.5, 0.5, false) - 0.5).abs() < 0.2);
        // The placeholder spot keeps its shape on dark paper.
        let spot = spot();
        assert!(spot.at(0.56, 0.44, true) > 0.9 && spot.at(0.02, 0.98, true) < 0.05);
    }

    #[test]
    fn palettes_keep_type_readable_on_every_colour() {
        let hues = [[0.6, 0.2, 0.05], [0.8, -0.05, 0.15], [0.5, -0.1, -0.12], [0.7, 0., 0.], [0.85, -0.02, 0.16]];
        for base in hues {
            for (page, dark) in [(hex(0xfbfbfa), false), (hex(0x17171b), true)] {
                let t = tone(hue_set(&[base], base), page, dark);
                for (fill, on) in t.set() {
                    let gap = (to_lab(fill)[0] - to_lab(on)[0]).abs();
                    assert!(gap >= 0.28, "{base:?} dark={dark}: lightness gap {gap}");
                }
                // The paper stays close to the page, so ink on it keeps its contrast.
                let drift = (to_lab(t.paper)[0] - to_lab(page)[0]).abs();
                assert!(drift < 0.08, "paper drifted {drift}");
                // The three steps stay distinct: mid, deep and light.
                assert!(to_lab(t.b)[0] < to_lab(t.a)[0] && to_lab(t.a)[0] < to_lab(t.c)[0], "{base:?} dark={dark}");
            }
        }
    }

    #[test]
    fn palette_finds_distinct_hues_strongest_first() {
        // 10×10 BGRA: mostly red, a blue band and a grey stripe.
        let mut px = Vec::new();
        for y in 0..10 {
            for _ in 0..10 {
                match y {
                    0..2 => px.extend([128, 128, 128, 255]),
                    2..4 => px.extend([200, 90, 30, 255]),
                    _ => px.extend([40, 40, 220, 255]),
                }
            }
        }
        let found = palette_of(&px, 10, 10).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0][1] > 0.1 && found[0][2] > 0.0, "red first: {:?}", found[0]);
        assert!(found[1][2] < -0.05, "then blue: {:?}", found[1]);
        let grey: Vec<u8> = (0..4 * 16).map(|i| if i % 4 == 3 { 255 } else { 120 }).collect();
        assert!(palette_of(&grey, 4, 4).unwrap().is_empty());
        // A grey cover still gets three hues to paint with.
        let set = hue_set(&[], [0.6, 0., 0.]);
        assert!(set.iter().all(|v| polar(*v).2 >= 0.03));
    }

    #[test]
    fn codec_names_read_as_formats() {
        assert_eq!(codec_label("mp3float"), Some(("MP3".into(), true)));
        assert_eq!(codec_label("FLAC"), Some(("FLAC".into(), false)));
        assert_eq!(codec_label("aac_fixed"), Some(("AAC".into(), true)));
        assert_eq!(codec_label("M4A · AAC"), Some(("M4A · AAC".into(), true)));
        assert_eq!(codec_label("M4A · ALAC · 24 bit"), Some(("M4A · ALAC".into(), false)));
        assert_eq!(codec_label("FLAC · 96k/24b"), Some(("FLAC".into(), false)));
        assert_eq!(codec_label("pcm_s24le"), Some(("PCM".into(), false)));
        assert_eq!(codec_label("  "), None);
    }

    #[test]
    fn headlines_shrink_to_fit_two_lines() {
        assert_eq!(headline_size("晴天", 400., &[54., 48., 42.]), 54.);
        let long = "A Very Long Song Title That Goes On And On Forever";
        assert!(headline_size(long, 400., &[54., 48., 42., 36., 32., 28.]) < 54.);
    }
}
