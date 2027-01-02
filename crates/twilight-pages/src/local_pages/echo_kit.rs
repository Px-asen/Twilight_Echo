//! Shared pieces of the default preset's flat pages: the cover-derived palette, halftone
//! screens read from covers, time-derived motion and a few flat shapes and type helpers.
//!
//! The local Echo home and the streaming home both build on these, so the two pages share one
//! visual language: pale paper or bold colour fields tinted by a cover, printed dots and MiSans.

use super::home_shelves_css::{Painted, Pose};
use chrono::{Datelike, NaiveDate};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Canvas, Div, ElementId, Entity, FontFeatures, FontWeight, Hsla,
    Pixels, Rgba, SharedString, Window, canvas, div, fill, point, px, size,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_gpu_fx::color::{oklab_to_gamut_srgb, srgb_to_oklab};
use twilight_ui::marquee::{FADE_LEFT, GAP, Strip};
use twilight_ui::resolve_image_source;
pub use twilight_shell::echo::*;
pub use super::folder_echo::jacket;
pub use super::song_echo::{Kit, solid_wash};

/// What the local pages tell a view they host about the Echo look and what is playing.
#[derive(Clone, Debug, Default)]
pub struct EchoHost {
    /// Entrances and transitions may move.
    pub motion: bool,
    /// The artist and album of the song that is current, when the pages know it.
    pub playing: Option<(String, String)>,
    /// Music is playing.
    pub is_playing: bool,
}

pub const TONE_SECS: f32 = 1.1;

thread_local! {
    static SHARED_HUES: RefCell<HashMap<String, [[f32; 3]; 3]>> = RefCell::new(HashMap::new());
}

/// Hues one view printed a page in, for another view on the same page to read: the artist
/// profile shares the hues of its band so the songs below it take the same tone. Keyed by what
/// the page shows, so a page never reads another's colours.
pub fn share_hues(key: &str, hues: [[f32; 3]; 3]) {
    SHARED_HUES.with(|t| {
        let mut t = t.borrow_mut();
        if t.get(key) == Some(&hues) {
            return;
        }
        if t.len() >= 64 {
            t.clear();
        }
        t.insert(key.to_string(), hues);
    });
}

/// The hues shared for `key`, when a view has printed them.
pub fn shared_hues(key: &str) -> Option<[[f32; 3]; 3]> {
    SHARED_HUES.with(|t| t.borrow().get(key).copied())
}

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------


pub fn lab(l: f32, a: f32, b: f32) -> Hsla {
    let [r, g, bl] = oklab_to_gamut_srgb(l as f64, a as f64, b as f64);
    Rgba { r: r as f32, g: g as f32, b: bl as f32, a: 1. }.into()
}

pub fn to_lab(c: Hsla) -> [f32; 3] {
    let c: Rgba = c.into();
    let v = srgb_to_oklab(c.r as f64, c.g as f64, c.b as f64);
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

/// The cover-derived palette. `a`, `b` and `c` are three hues of the cover set to a mid, a
/// deep and a light step; the stage prints its halftone with them on `paper`, a pale tint of
/// `a`. `accent` is the first hue tuned for marks on the page.
#[derive(Clone, Copy)]
pub struct Tone {
    pub paper: Hsla,
    pub a: Hsla,
    pub b: Hsla,
    pub c: Hsla,
    pub on_a: Hsla,
    pub on_b: Hsla,
    pub on_c: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub wash: Hsla,
}

impl Tone {
    /// The three composition colours, each with the colour that reads on it.
    pub fn set(&self) -> [(Hsla, Hsla); 3] {
        [(self.a, self.on_a), (self.b, self.on_b), (self.c, self.on_c)]
    }
}

/// Unit hue direction and chroma of an OkLab colour.
pub fn polar(v: [f32; 3]) -> (f32, f32, f32) {
    let c = (v[1] * v[1] + v[2] * v[2]).sqrt();
    if c > 1e-4 { (v[1] / c, v[2] / c, c) } else { (1., 0., 0.) }
}

pub fn hue_deg(v: [f32; 3]) -> f32 {
    v[2].atan2(v[1]).to_degrees().rem_euclid(360.)
}

/// Yellows and greens turn muddy when deep, so they take the light step.
pub fn sunny(v: [f32; 3]) -> bool {
    (70. ..165.).contains(&hue_deg(v))
}

pub fn rotate(v: [f32; 3], deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c]
}

/// Three hues to build the palette from: the cover's own, topped up with harmonies of the
/// strongest one (a neighbour and a near-complement) when the cover has fewer.
pub fn hue_set(found: &[[f32; 3]], fallback: [f32; 3]) -> [[f32; 3]; 3] {
    if let Some(fixed) = fixed_hues() {
        return fixed;
    }
    let vivid = |v: &[f32; 3]| polar(*v).2 >= 0.03;
    let first = found.first().copied().filter(vivid).or(Some(fallback).filter(vivid)).unwrap_or([0.6, -0.03, -0.12]);
    let second = found.get(1).copied().unwrap_or_else(|| rotate(first, 40.));
    let third = found.get(2).copied().unwrap_or_else(|| rotate(first, 160.));
    [first, second, third]
}

/// The look's fixed accent, spread into the same three-hue rhythm a cover gives:
/// the accent, a neighbour and a near-complement. `None` while colours follow covers.
pub fn fixed_hues() -> Option<[[f32; 3]; 3]> {
    // Both tones share the accent's hue; the dark tone's own lightness is set by `tone`.
    let accent = twilight_ui::nova::fixed_accent(false)?;
    let first = to_lab(accent);
    if polar(first).2 < 0.03 {
        // A grey accent keeps every field grey instead of inventing a hue.
        return Some([first; 3]);
    }
    Some([first, rotate(first, 40.), rotate(first, 160.)])
}

/// Builds the palette with fixed lightness steps, so every cover gives the same rhythm of a
/// mid, a deep and a light colour, whatever its own contrast.
pub fn tone(hues: [[f32; 3]; 3], page: Hsla, dark: bool) -> Tone {
    let [h1, mut h2, mut h3] = fixed_hues().unwrap_or(hues);
    if sunny(h2) && !sunny(h3) {
        std::mem::swap(&mut h2, &mut h3);
    }
    // A grey hue (a grey fixed accent) keeps zero chroma; the look scales the rest.
    let k = twilight_ui::nova::chroma();
    let at = |v: [f32; 3], l: f32, c: f32| {
        let (ca, sa, raw) = polar(v);
        let c = if raw < 0.03 { 0. } else { c * k };
        lab(l, ca * c, sa * c)
    };
    let tint = twilight_ui::nova::tint();
    let lift = |v: [f32; 3], by: f32| if sunny(v) { by } else { 0. };
    let c1 = polar(h1).2;
    let a = at(h1, if dark { 0.68 } else { 0.6 } + lift(h1, 0.08), c1.clamp(0.11, 0.16));
    let b = at(h2, if dark { 0.5 } else { 0.43 } + lift(h2, 0.15), 0.12);
    let c = at(h3, if dark { 0.8 } else { 0.84 } + lift(h3, 0.03), 0.1);
    let accent = at(h1, if dark { 0.76 } else { 0.56 } + lift(h1, 0.06), c1.clamp(0.1, 0.16));
    let on = |x: Hsla| if to_lab(x)[0] > 0.66 { hex(0x17171b) } else { hex(0xfbfbfa) };
    Tone {
        paper: mix(page, a, (if dark { 0.1 } else { 0.08 }) * tint),
        a,
        b,
        c,
        on_a: on(a),
        on_b: on(b),
        on_c: on(c),
        accent,
        on_accent: on(accent),
        wash: accent.opacity((if dark { 0.14 } else { 0.1 }) * tint.clamp(0.25, 1.6)),
    }
}

/// A bold colour field from a cover, with the colours that read on it. Deep and saturated for
/// most covers; pale for yellows and greens on a light page, which turn muddy when deep.
#[derive(Clone, Copy)]
pub struct Field {
    pub bg: Hsla,
    pub text: Hsla,
    pub soft: Hsla,
    pub faint: Hsla,
    /// Plates set on the field, a step off its own colour.
    pub plate: Hsla,
    /// Two inks for marks on the field.
    pub ink: Hsla,
    pub ink2: Hsla,
    pub pill: Hsla,
    pub on_pill: Hsla,
    pub light: bool,
}

/// An OkLab colour of hue `v` at lightness `l` and chroma `c`.
pub fn field_at(v: [f32; 3], l: f32, c: f32) -> Hsla {
    let (ca, sa, _) = polar(v);
    lab(l, ca * c, sa * c)
}

pub fn color_field(hues: [[f32; 3]; 3], dark: bool) -> Field {
    let hues = fixed_hues().unwrap_or(hues);
    let k = twilight_ui::nova::chroma();
    let at = |v: [f32; 3], l: f32, c: f32| field_at(v, l, if polar(v).2 < 0.03 { 0. } else { c * k });
    let vivid = |h: &[f32; 3]| polar(*h).2 >= 0.03;
    let k = hues.iter().position(|h| vivid(h) && !sunny(*h)).unwrap_or(0);
    let pick = hues[k];
    let mut rest = hues.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, h)| *h);
    let (h2, h3) = (rest.next().unwrap_or(pick), rest.next().unwrap_or(pick));
    let c = polar(pick).2;
    let light = sunny(pick) && !dark;
    if light {
        let bg = at(pick, 0.9, c.clamp(0.07, 0.1));
        let text = at(pick, 0.25, 0.045);
        Field {
            bg,
            text,
            soft: text.opacity(0.66),
            faint: text.opacity(0.12),
            plate: mix(bg, text, 0.07),
            ink: at(h2, 0.47 + if sunny(h2) { 0.08 } else { 0. }, 0.13),
            ink2: at(h3, 0.62, 0.11),
            pill: text,
            on_pill: bg,
            light,
        }
    } else {
        let chroma = if sunny(pick) { c.clamp(0.06, 0.08) } else { c.clamp(0.09, 0.14) };
        let bg = at(pick, if dark { 0.31 } else { 0.38 }, chroma);
        let text = at(pick, 0.975, 0.012);
        let pill = at(h2, 0.89, 0.09);
        Field {
            bg,
            text,
            soft: text.opacity(0.7),
            faint: text.opacity(0.14),
            plate: mix(bg, text, 0.075),
            ink: at(h2, 0.85, 0.12),
            ink2: at(h3, 0.7, 0.12),
            pill,
            on_pill: at(pick, 0.26, chroma.min(0.1)),
            light,
        }
    }
}

/// What the page reads from a cover: its hues, strongest first and empty for grey covers, and
/// its tones as a halftone screen.
pub struct CoverInfo {
    pub hues: Vec<[f32; 3]>,
    pub screen: Option<Rc<Screen>>,
}

/// Ink coverage on a coarse grid, 0 to 1 per cell.
pub struct Screen {
    pub n: usize,
    pub ink: Vec<f32>,
    /// Covers print their dark tones on light paper and their light tones on dark paper. The
    /// placeholder keeps its shape in both.
    pub invert_in_dark: bool,
}

impl Screen {
    /// Bilinear coverage at `u`, `v` (0..1 across the image); outside it, the nearest edge.
    pub fn at(&self, u: f32, v: f32, dark: bool) -> f32 {
        let n = self.n;
        let last = (n - 1) as f32;
        let fx = (u * n as f32 - 0.5).clamp(0., last);
        let fy = (v * n as f32 - 0.5).clamp(0., last);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let g = |x: usize, y: usize| self.ink[y * n + x];
        let top = g(x0, y0) + (g(x1, y0) - g(x0, y0)) * tx;
        let bottom = g(x0, y1) + (g(x1, y1) - g(x0, y1)) * tx;
        let v = top + (bottom - top) * ty;
        if dark && self.invert_in_dark { 1. - v } else { v }
    }
}

thread_local! {
    static COVERS: RefCell<HashMap<String, (Instant, Rc<CoverInfo>)>> = RefCell::new(HashMap::new());
    static COVER_HUES: RefCell<HashMap<String, (Instant, Rc<Vec<[f32; 3]>>)>> = RefCell::new(HashMap::new());
    /// A soft round spot, printed when there is no cover to screen.
    static SPOT: Rc<Screen> = Rc::new(spot());
}

/// Only the cover's hues once its pixels are loaded — skips the expensive 48×48×9 halftone
/// screen computation for card grids and stages that only tint from the cover's palette.
pub fn cover_hues(url: &str, w: &mut Window, cx: &mut App) -> Result<Rc<Vec<[f32; 3]>>, ()> {
    if let Some(hit) = COVER_HUES.with(|t| t.borrow_mut().get_mut(url).map(|(used, hues)| {
        *used = Instant::now();
        hues.clone()
    })) {
        return Ok(hit);
    }
    if let Some(hit) = COVERS.with(|t| t.borrow_mut().get_mut(url).map(|(used, info)| {
        *used = Instant::now();
        Rc::new(info.hues.clone())
    })) {
        COVER_HUES.with(|t| {
            let mut t = t.borrow_mut();
            if t.len() >= 512 && let Some(oldest) = t.iter().min_by_key(|(_, (used, _))| *used).map(|(url, _)| url.clone()) {
                t.remove(&oldest);
            }
            t.insert(url.to_string(), (Instant::now(), hit.clone()));
        });
        return Ok(hit);
    }
    let data = resolve_image_source(url).use_data(None, w, cx).ok_or(())?;
    let hues = data
        .ok()
        .and_then(|image| {
            let bytes = image.as_bytes(0)?;
            let size = image.size(0);
            let (width, height) = (size.width.0 as usize, size.height.0 as usize);
            palette_of(bytes, width, height)
        })
        .unwrap_or_default();
    let hues = Rc::new(hues);
    COVER_HUES.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() >= 512 && let Some(oldest) = t.iter().min_by_key(|(_, (used, _))| *used).map(|(url, _)| url.clone()) {
            t.remove(&oldest);
        }
        t.insert(url.to_string(), (Instant::now(), hues.clone()));
    });
    Ok(hues)
}

/// The cover's hues and screen once its pixels are loaded. Returns `Err(())` while loading.
pub fn cover_info(url: &str, w: &mut Window, cx: &mut App) -> Result<Rc<CoverInfo>, ()> {
    if let Some(hit) = COVERS.with(|t| t.borrow_mut().get_mut(url).map(|(used, info)| {
        *used = Instant::now();
        info.clone()
    })) {
        return Ok(hit);
    }
    let data = resolve_image_source(url).use_data(None, w, cx).ok_or(())?;
    let info = data
        .ok()
        .and_then(|image| {
            let bytes = image.as_bytes(0)?;
            let size = image.size(0);
            let (width, height) = (size.width.0 as usize, size.height.0 as usize);
            Some(CoverInfo { hues: palette_of(bytes, width, height).unwrap_or_default(), screen: screen_of(bytes, width, height).map(Rc::new) })
        })
        .unwrap_or(CoverInfo { hues: Vec::new(), screen: None });
    let info = Rc::new(info);
    COVERS.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() >= 256 && let Some(oldest) = t.iter().min_by_key(|(_, (used, _))| *used).map(|(url, _)| url.clone()) {
            t.remove(&oldest);
        }
        t.insert(url.to_string(), (Instant::now(), info.clone()));
    });
    Ok(info)
}

/// The tones of a BGRA image on a 48×48 grid as ink coverage, auto-levelled so every cover
/// prints with the full run of dot sizes. Transparent pixels read as paper.
pub fn screen_of(bgra: &[u8], width: usize, height: usize) -> Option<Screen> {
    const N: usize = 48;
    const S: usize = 3;
    if width == 0 || height == 0 || bgra.len() < width * height * 4 {
        return None;
    }
    let mut light = Vec::with_capacity(N * N);
    for j in 0..N {
        for i in 0..N {
            let mut sum = 0f32;
            for sj in 0..S {
                for si in 0..S {
                    let x = (((i * S + si) * 2 + 1) * width / (N * S * 2)).min(width - 1);
                    let y = (((j * S + sj) * 2 + 1) * height / (N * S * 2)).min(height - 1);
                    let o = (y * width + x) * 4;
                    let l = srgb_to_oklab(bgra[o + 2] as f64 / 255., bgra[o + 1] as f64 / 255., bgra[o] as f64 / 255.)[0] as f32;
                    let a = bgra[o + 3] as f32 / 255.;
                    sum += l * a + (1. - a);
                }
            }
            light.push(sum / (S * S) as f32);
        }
    }
    let mut sorted = light.clone();
    sorted.sort_by(f32::total_cmp);
    let (mut lo, mut hi) = (sorted[sorted.len() * 4 / 100], sorted[sorted.len() * 96 / 100]);
    // A nearly flat cover prints as an even mid tone rather than noise stretched to full range.
    if hi - lo < 0.12 {
        let mid = (lo + hi) / 2.;
        (lo, hi) = (mid - 0.06, mid + 0.06);
    }
    let ink = light.iter().map(|l| (1. - (l - lo) / (hi - lo)).clamp(0., 1.)).collect();
    Some(Screen { n: N, ink, invert_in_dark: true })
}

pub fn spot() -> Screen {
    const N: usize = 48;
    let ink = (0..N * N)
        .map(|i| {
            let (x, y) = (((i % N) as f32 + 0.5) / N as f32, ((i / N) as f32 + 0.5) / N as f32);
            let d = ((x - 0.56).powi(2) + (y - 0.44).powi(2)).sqrt();
            let t = ((d - 0.08) / 0.34).clamp(0., 1.);
            1. - t * t * (3. - 2. * t)
        })
        .collect();
    Screen { n: N, ink, invert_in_dark: false }
}

pub fn spot_screen() -> Rc<Screen> {
    SPOT.with(|s| s.clone())
}

/// Up to three distinct hues of a BGRA image, strongest first: a chroma-weighted hue histogram
/// over a sample grid, taking peaks at least 45° apart. Grey images give none.
pub fn palette_of(bgra: &[u8], width: usize, height: usize) -> Option<Vec<[f32; 3]>> {
    if width == 0 || height == 0 || bgra.len() < width * height * 4 {
        return None;
    }
    const N: usize = 40;
    const BINS: usize = 24;
    let mut bins = [[0f32; 4]; BINS];
    let mut count = 0f32;
    for j in 0..N {
        for i in 0..N {
            let x = ((i * 2 + 1) * width / (N * 2)).min(width - 1);
            let y = ((j * 2 + 1) * height / (N * 2)).min(height - 1);
            let o = (y * width + x) * 4;
            if bgra[o + 3] < 128 {
                continue;
            }
            let v = srgb_to_oklab(bgra[o + 2] as f64 / 255., bgra[o + 1] as f64 / 255., bgra[o] as f64 / 255.);
            let (l, a, b) = (v[0] as f32, v[1] as f32, v[2] as f32);
            count += 1.;
            let c = (a * a + b * b).sqrt();
            if !(0.16..=0.96).contains(&l) || c < 0.03 {
                continue;
            }
            let wgt = c * (1.1 - (l - 0.6).abs());
            let bin = ((b.atan2(a) / TAU).rem_euclid(1.) * BINS as f32) as usize % BINS;
            let slot = &mut bins[bin];
            slot[0] += wgt;
            slot[1] += l * wgt;
            slot[2] += a * wgt;
            slot[3] += b * wgt;
        }
    }
    if count < 1. {
        return None;
    }
    let total: f32 = bins.iter().map(|b| b[0]).sum();
    if total < count * 0.006 {
        return Some(Vec::new());
    }
    let score = |k: usize| bins[k][0] + 0.5 * (bins[(k + BINS - 1) % BINS][0] + bins[(k + 1) % BINS][0]);
    let apart = |x: usize, y: usize| {
        let d = x.abs_diff(y);
        d.min(BINS - d) >= 3
    };
    let mut picked: Vec<usize> = Vec::new();
    let mut top = 0f32;
    while picked.len() < 3 {
        let Some(k) = (0..BINS).filter(|k| picked.iter().all(|p| apart(*k, *p))).max_by(|x, y| score(*x).total_cmp(&score(*y))) else {
            break;
        };
        let s = score(k);
        if picked.is_empty() {
            top = s;
        } else if s <= 0. || s < top * 0.12 {
            break;
        }
        picked.push(k);
    }
    Some(
        picked
            .into_iter()
            .filter_map(|best| {
                let mut acc = [0f32; 4];
                for k in [(best + BINS - 1) % BINS, best, (best + 1) % BINS] {
                    for (dst, src) in acc.iter_mut().zip(bins[k]) {
                        *dst += src;
                    }
                }
                (acc[0] > 0.).then(|| [acc[1] / acc[0], acc[2] / acc[0], acc[3] / acc[0]])
            })
            .collect(),
    )
}

pub struct ToneFade {
    pub key: Option<String>,
    pub from: [[f32; 3]; 3],
    pub to: [[f32; 3]; 3],
    pub at: Instant,
}

/// Blends two hue sets around the hue circle, so a crossfade never passes through grey.
pub fn blend_hues(from: [[f32; 3]; 3], to: [[f32; 3]; 3], t: f32) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| {
        let (f, g) = (from[i], to[i]);
        let (fa, ga) = (f[2].atan2(f[1]), g[2].atan2(g[1]));
        let mut d = (ga - fa).rem_euclid(TAU);
        if d > PI {
            d -= TAU;
        }
        let angle = fa + d * t;
        let c = polar(f).2 + (polar(g).2 - polar(f).2) * t;
        [f[0] + (g[0] - f[0]) * t, c * angle.cos(), c * angle.sin()]
    })
}

// ---------------------------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------------------------


/// Paint-only translate/scale that keeps the element's layout box.
pub fn posed(el: impl IntoElement, scale: f32, x: f32, y: f32) -> AnyElement {
    let el = el.into_any_element();
    if (scale - 1.).abs() < 1e-4 && x.abs() < 0.01 && y.abs() < 0.01 {
        return el;
    }
    Painted { child: el, pose: Rc::new(Cell::new(Pose { scale: scale.max(0.01), x, y })) }.into_any_element()
}

/// Reading speed of a rolling label, in pixels a second, and the rest before each lap.
const ROLL_SPEED: f32 = 40.;
const ROLL_REST: f32 = 0.7;

/// How far a rolling label has travelled `t` seconds after the pointer arrived.
fn roll_at(t: f32, lap: f32) -> f32 {
    ((t.max(0.) % (ROLL_REST + lap / ROLL_SPEED)) - ROLL_REST).max(0.) * ROLL_SPEED
}

/// Where it is on the way back to rest, `k` running from 1 to 0: over the shorter way round.
fn roll_back(from: f32, lap: f32, k: f32) -> f32 {
    if from * 2. > lap { lap - (lap - from) * k } else { from * k }
}

#[derive(Default)]
struct Roll {
    text: SharedString,
    /// The line is wider than its box, as measured last frame.
    over: bool,
    since: Option<Instant>,
    /// Travel when the pointer left, and travel painted last.
    left: f32,
    shown: f32,
}

/// One line that ends in an ellipsis at rest and rolls through its full text while its owner is
/// hovered. Type comes from the parent; lines that fit never move.
pub fn roll(id: impl Into<ElementId>, text: impl Into<SharedString>, state: &Entity<Hover>, hv: f32, mo: &Mo, w: &mut Window, cx: &mut App) -> Div {
    let text: SharedString = text.into();
    let still = div().w_full().min_w_0().truncate().child(text.clone());
    let line = div().relative().w_full().min_w_0();
    let hovered = state.read(cx).to > 0.5;
    let roll = w.use_keyed_state(id, cx, |_, _| Rc::new(RefCell::new(Roll::default()))).read(cx).clone();
    if !mo.on || (!hovered && hv <= 0.) {
        *roll.borrow_mut() = Roll::default();
        return line.child(still);
    }
    let rolling = {
        let mut r = roll.borrow_mut();
        if r.text != text {
            *r = Roll { text: text.clone(), ..Default::default() };
        }
        r.over
    };
    let strip = canvas(
        move |b, w, cx| {
            let style = w.text_style();
            let font_size = style.font_size.to_pixels(w.rem_size());
            // Shaping takes a single line, and tags do carry line breaks.
            let shown = if text.contains(['\n', '\r']) { text.replace(['\n', '\r'], " ").into() } else { text.clone() };
            let line = w.text_system().layout_line(shown.clone(), font_size, &[style.to_run(shown.len())], None);
            let lap = line.width.as_f32() + GAP;
            let mut r = roll.borrow_mut();
            r.over = line.width > b.size.width + px(0.5);
            if !r.over {
                r.since = None;
                (r.left, r.shown) = (0., 0.);
            } else if hovered {
                let now = Instant::now();
                // Coming back before it has settled, it carries on from where it is.
                let ahead = if r.shown > 0. { ROLL_REST + r.shown / ROLL_SPEED } else { 0. };
                let since = *r.since.get_or_insert_with(|| now.checked_sub(Duration::from_secs_f32(ahead)).unwrap_or(now));
                r.shown = roll_at((now - since).as_secs_f32(), lap);
                r.left = r.shown;
                w.request_animation_frame();
            } else {
                r.since = None;
                r.shown = roll_back(r.left, lap, hv);
            }
            if cx.has_global::<twilight_ui::audit::NativeUiAudit>() {
                let values = &mut cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values;
                values.insert(format!("roll-{shown}"), format!("{{\"over\":{},\"x\":{},\"lap\":{lap}}}", r.over, r.shown));
            }
            Strip {
                line,
                font_size,
                line_height: style.line_height_in_pixels(w.rem_size()),
                ink: style.color,
                x: -r.shown,
                left: r.shown.min(lap - r.shown).clamp(0., FADE_LEFT),
                over: r.over,
            }
        },
        move |b, strip, w, _| {
            if rolling {
                strip.paint(b, w);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();
    line.child(still.when(rolling, |d| d.invisible())).child(strip)
}

/// Fade and lift entrance.
pub fn rise<E: Styled + IntoElement>(el: E, k: f32, dist: f32) -> AnyElement {
    if k >= 1. {
        return el.into_any_element();
    }
    posed(el.opacity(k), 1., 0., dist * (1. - k))
}


/// Where a section was painted last frame, and when it first came into view.
pub struct Seen {
    pub span: Rc<Cell<Option<(f32, f32)>>>,
    pub at: Option<Instant>,
}

/// The halftone being printed, morphing from the previous one when the cover changes.
pub struct ScreenFade {
    pub key: Option<String>,
    pub from: Option<Rc<Screen>>,
    pub to: Option<Rc<Screen>>,
    pub at: Instant,
}

// ---------------------------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------------------------


pub fn record(id: &'static str) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx)
}

// ---------------------------------------------------------------------------------------------
// Type & small helpers
// ---------------------------------------------------------------------------------------------

pub fn hei(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::hei())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * twilight_ui::nova::leading(1.45)).round()))
}
pub fn figure(size: f32, weight: FontWeight) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(twilight_ui::nova::num())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * 1.1).round()))
        .whitespace_nowrap()
        .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
}
pub fn mono(size: f32) -> Div {
    let size = twilight_ui::nova::text(size);
    div()
        .font_family(MONO)
        .font_weight(twilight_ui::nova::weight(FontWeight::SEMIBOLD))
        .text_size(px(size))
        .line_height(px((size * 1.3).round()))
        .whitespace_nowrap()
}

pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
pub fn clock_text(sec: f64) -> String {
    let s = sec.max(0.) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
/// Keep an M4A codec with the container, but leave rate and depth for the details line.
pub fn badge_format(badge: &str) -> &str {
    let mut parts = badge.split('·').map(str::trim);
    let first = parts.next().unwrap_or_default();
    if first.eq_ignore_ascii_case("M4A") && let Some(codec) = parts.next() {
        if codec.eq_ignore_ascii_case("AAC") { return "M4A · AAC"; }
        if codec.eq_ignore_ascii_case("ALAC") { return "M4A · ALAC"; }
    }
    first
}

pub fn khz(rate: i64) -> String {
    if rate % 1000 == 0 { format!("{} kHz", rate / 1000) } else { format!("{:.1} kHz", rate as f64 / 1000.) }
}
pub fn hours_text(minutes: f64) -> String {
    let h = minutes / 60.;
    if h < 10. { format!("{h:.1}") } else { grouped(h.round() as u64) }
}
/// "38 分钟" / "2.4 小时".
pub fn duration_words(minutes: f64, en: bool) -> String {
    if minutes < 60. {
        let m = minutes.round().max(0.) as u64;
        if en { format!("{m} min") } else { format!("{m} 分钟") }
    } else {
        let h = minutes / 60.;
        let v = if h >= 100. { format!("{}", h.round() as u64) } else { format!("{h:.1}") };
        if en { format!("{v} h") } else { format!("{v} 小时") }
    }
}
pub fn weekday_name(i: usize, en: bool) -> &'static str {
    if en {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][i % 7]
    } else {
        ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][i % 7]
    }
}
pub fn month_name(m: u32) -> &'static str {
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m as usize + 11) % 12]
}
pub fn date_words(d: NaiveDate, en: bool) -> String {
    let wd = weekday_name(d.weekday().num_days_from_sunday() as usize, en);
    if en { format!("{wd}, {} {}", month_name(d.month()), d.day()) } else { format!("{}月{}日 · {wd}", d.month(), d.day()) }
}

/// Rough rendered width of `text` at `size`: CJK full-width, Latin about half.
pub fn text_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { if c == ' ' { 0.28 } else { 0.56 } } else { 1. })
        .sum::<f32>()
        * size
}

/// Largest headline size that keeps `text` within two lines of `width`. `sizes` are stock
/// sizes; the result already carries the look's title scale (`nova::title`), so callers pass
/// it straight to a text helper and never scale it again.
pub fn headline_size(text: &str, width: f32, sizes: &[f32]) -> f32 {
    use twilight_ui::nova;
    for &s in sizes {
        let s = nova::title(s);
        if text_width(text, nova::text(s)) <= width * 1.85 {
            return s;
        }
    }
    nova::title(*sizes.last().unwrap_or(&30.))
}

pub fn initial(title: &str) -> String {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "♪".into())
}

/// A play triangle that folds into two pause bars as `pause` goes from 0 to 1. The triangle
/// is cut down the middle and each half eases onto one bar, so the change reads as one shape.
pub fn play_pause_mark(color: Hsla, side: f32, pause: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let k = cubic_io(pause);
            let s = side;
            let lerp = |p: [(f32, f32); 4], q: [(f32, f32); 4]| -> Pts {
                p.iter().zip(q.iter()).map(|(a, c)| ((a.0 + (c.0 - a.0) * k) * s, (a.1 + (c.1 - a.1) * k) * s)).collect()
            };
            let left = lerp([(0.2, 0.06), (0.58, 0.28), (0.58, 0.72), (0.2, 0.94)], [(0.18, 0.1), (0.4, 0.1), (0.4, 0.9), (0.18, 0.9)]);
            let right = lerp([(0.58, 0.28), (0.96, 0.5), (0.96, 0.5), (0.58, 0.72)], [(0.6, 0.1), (0.82, 0.1), (0.82, 0.9), (0.6, 0.9)]);
            fill_polys(w, o, &[left, right], color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A round arrow for reloading, turned by `angle` radians.
pub fn reload_mark(color: Hsla, side: f32, angle: f32, width: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (c, r) = (side / 2., side / 2. - width);
            let a0 = angle - 0.2;
            let a1 = a0 + TAU * 0.78;
            stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, width, color);
            let (ex, ey) = (c + r * a1.cos(), c + r * a1.sin());
            let (tx, ty) = (-a1.sin(), a1.cos());
            let (nx, ny) = (a1.cos(), a1.sin());
            let hd = side * 0.28;
            fill_polys(
                w,
                o,
                &[vec![(ex + tx * hd, ey + ty * hd), (ex + nx * hd * 0.62, ey + ny * hd * 0.62), (ex - nx * hd * 0.62, ey - ny * hd * 0.62)]],
                color,
            );
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// An open chevron pointing down; `flip` turns it to point up.
pub fn chevron_mark(color: Hsla, side: f32, flip: f32, width: f32) -> Canvas<()> {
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

/// A tick that draws itself from its short arm to its long arm as `k` goes from 0 to 1.
pub fn tick_mark(color: Hsla, side: f32, k: f32, width: f32) -> Canvas<()> {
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

/// A small halftone ramp, dots thinning from left to right: the page's mark.
pub fn dots_mark(color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let p = side / 4.;
            for row in 0..3 {
                for col in 0..4 {
                    let x = p * (col as f32 + 0.5 + if row == 1 { 0.5 } else { 0. });
                    let y = side / 2. + (row as f32 - 1.) * p * 0.866;
                    let r = p * 0.5 * (1. - x / side).max(0.).sqrt();
                    if r < 0.5 {
                        continue;
                    }
                    let d = px(r * 2.);
                    w.paint_quad(fill(Bounds::new(point(b.origin.x + px(x - r), b.origin.y + px(y - r)), size(d, d)), color).corner_radii(px(r)));
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rolling_label_rests_reads_through_and_starts_over() {
        let lap = 200.;
        let trip = ROLL_REST + lap / ROLL_SPEED;
        assert_eq!(roll_at(0., lap), 0.);
        assert_eq!(roll_at(ROLL_REST, lap), 0.);
        assert!((roll_at(ROLL_REST + 1., lap) - ROLL_SPEED).abs() < 0.01);
        assert!((roll_at(trip - 0.01, lap) - lap).abs() < 1.);
        assert_eq!(roll_at(trip + 0.1, lap), 0.);
    }

    #[test]
    fn a_rolling_label_settles_the_short_way_round() {
        assert_eq!(roll_back(60., 200., 1.), 60.);
        assert_eq!(roll_back(60., 200., 0.), 0.);
        assert_eq!(roll_back(150., 200., 1.), 150.);
        // A whole lap looks the same as none.
        assert_eq!(roll_back(150., 200., 0.), 200.);
    }
}
