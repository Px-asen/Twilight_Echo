//! The drawing on each page's hero: the live spectrum as a radial bloom, the EQ curve, the chain
//! as a line with its stations, the resampler turning sparse samples into a dense wave, and the
//! library as a fanned hand of cards. All flat, drawn in white and the page's spark colour.

use super::*;

/// The colours a drawing is made of.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    /// The hero's field, for cut-outs.
    pub field: Hsla,
    pub spark: Hsla,
}

pub(super) struct Station {
    processing: bool,
    enabled: bool,
    selected: bool,
}

/// What the drawing of the open page shows, gathered from the model once per render.
#[derive(Default)]
pub(super) struct Live {
    /// Spectrum levels, 0..1, bucketed from low to high frequency.
    levels: Vec<f32>,
    /// Momentary loudness, 0..1 over -60..0 LUFS.
    loud: Option<f32>,
    /// The EQ response: (position 0..1 on a log axis, dB).
    curve: Vec<(f32, f32)>,
    /// Active bands: (position, dB on the curve, selected).
    bands: Vec<(f32, f32, bool)>,
    eq_on: bool,
    stations: Vec<Station>,
    /// Output rate over source rate.
    ratio: f32,
    /// Linear gain the headroom leaves.
    gain: f32,
}

fn bucket(levels: &[f32], n: usize) -> Vec<f32> {
    if levels.is_empty() {
        return Vec::new();
    }
    let len = levels.len();
    (0..n)
        .map(|i| {
            let a = (i * len / n).min(len - 1);
            let b = ((i + 1) * len / n).max(a + 1).min(len);
            levels[a..b].iter().copied().fold(0., f32::max)
        })
        .collect()
}

fn on_curve(curve: &[(f32, f32)], x: f32) -> f32 {
    match curve.iter().position(|(cx, _)| *cx >= x) {
        None => curve.last().map_or(0., |p| p.1),
        Some(0) => curve[0].1,
        Some(i) => {
            let (a, b) = (curve[i - 1], curve[i]);
            let t = if b.0 > a.0 { (x - a.0) / (b.0 - a.0) } else { 0. };
            a.1 + (b.1 - a.1) * t
        }
    }
}

impl Live {
    pub(super) fn gather(m: &DspWorkspaceModel, spectrum: Option<&eq_spectrum::Frame>) -> Self {
        let mut live = Live { ratio: 2., gain: 1., ..Live::default() };
        match m.active_tab {
            AudioWorkspaceTab::Overview => {
                if let Some(s) = spectrum {
                    live.levels = bucket(&s.levels, 36);
                }
                live.loud = m.overview.lufs_momentary.map(|v| ((v as f32 + 60.) / 60.).clamp(0., 1.));
            }
            AudioWorkspaceTab::Equalizer => {
                let rate = if m.eq_sample_rate_hz > 0. { m.eq_sample_rate_hz } else { 48_000. };
                live.curve = compute_composite_response(&m.eq_bands, m.eq_preamp_db, m.eq_mode, rate, 96)
                    .iter()
                    .map(|p| (freq_to_log_ratio(p.frequency) as f32, p.db as f32))
                    .collect();
                for (i, b) in m.eq_bands.iter().enumerate() {
                    if is_eq_band_active(b, m.eq_mode) {
                        let x = freq_to_log_ratio(b.frequency) as f32;
                        live.bands.push((x, on_curve(&live.curve, x), i == m.selected_band_idx));
                    }
                }
                live.eq_on = m.eq_enabled;
            }
            AudioWorkspaceTab::DspRack => {
                let quiet = m.direct_mode || !m.dsp_enabled;
                live.stations = m
                    .nodes
                    .iter()
                    .map(|n| Station {
                        processing: !m.dirty && !(quiet || n.bypassed || !n.enabled || !n.active),
                        enabled: n.enabled,
                        selected: m.selected_node_id.as_deref() == Some(n.id.as_str()),
                    })
                    .collect();
            }
            AudioWorkspaceTab::Output => {
                let out = &m.output_stage;
                let target = out.actual_sample_rate_hz.filter(|r| *r > 0).or_else(|| {
                    (out.target_rate_mode == DspOutputTargetRateMode::Fixed).then_some(out.fixed_sample_rate_hz)
                });
                if let (Some(src), Some(dst)) = (out.source_sample_rate_hz.filter(|r| *r > 0), target) {
                    live.ratio = (dst as f32 / src as f32).clamp(1., 4.);
                }
                if out.headroom_enabled {
                    live.gain = 10f32.powf(out.headroom_gain_db as f32 / 20.).clamp(0.2, 1.);
                }
            }
            AudioWorkspaceTab::Library => {}
        }
        live
    }
}

struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub(super) fn paint_motif(w: &mut Window, b: Bounds<Pixels>, tab: AudioWorkspaceTab, ink: Ink, t: f32, tilt: P, live: &Live) {
    let a = Area { x: b.origin.x.as_f32(), y: b.origin.y.as_f32(), w: b.size.width.as_f32(), h: b.size.height.as_f32() };
    if a.w < 60. || a.h < 60. {
        return;
    }
    match tab {
        AudioWorkspaceTab::Overview => bloom(w, &a, ink, t, tilt, live),
        AudioWorkspaceTab::Equalizer => curve(w, &a, ink, t, tilt, live),
        AudioWorkspaceTab::DspRack => line_map(w, &a, ink, t, tilt, live),
        AudioWorkspaceTab::Output => upsample(w, &a, ink, t, tilt, live),
        AudioWorkspaceTab::Library => hand(w, &a, ink, t, tilt),
    }
    twinkles(w, &a, ink, t, tilt);
}

/// A few twinkles scattered around the drawing, drifting the most with the pointer.
fn twinkles(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P) {
    for (i, (u, v, r)) in [(0.04, 0.16, 6.5), (0.97, 0.86, 5.), (0.9, 0.06, 4.), (0.1, 0.94, 3.5)].iter().enumerate() {
        let kp = kb(t, 0.7 + i as f32 * 0.12, 0.6);
        let c = (a.x + a.w * u + tilt.0 * 16., a.y + a.h * v + tilt.1 * 10.);
        star(w, c, r * kp, if i % 2 == 0 { ink.spark } else { white().opacity(0.7) });
    }
}

/// The live spectrum, mirrored into a radial bloom around a loudness dial.
fn bloom(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P, live: &Live) {
    let wh = white();
    let c = (a.x + a.w * 0.5 + tilt.0 * 10., a.y + a.h * 0.5 + tilt.1 * 6.);
    let rmax = (a.h * 0.5).min(a.w * 0.5);
    let r0 = rmax * 0.34;
    let kr = k(t, 0., 0.9);
    for (i, rr) in [1.0f32, 0.7].iter().enumerate() {
        let mut pts = circle(c, rmax * rr * (0.8 + 0.2 * kr));
        pts.push(pts[0]);
        dashed(w, &pts, 1., 2., 6., wh.opacity(0.16 * kr * (1. - i as f32 * 0.3)));
    }
    let n = 36;
    let idle = live.levels.len() < n || live.levels.iter().all(|l| *l < 0.05);
    let thick = (TAU * r0 / (n as f32 * 2.) * 0.55).clamp(2., 5.);
    let reach = rmax - r0 - 8.;
    for i in 0..n {
        let u = i as f32 / (n - 1) as f32;
        let lv = if idle {
            0.14 + 0.26 * ((u * 7.3).sin() * 0.5 + 0.5) * (1. - u * 0.55)
        } else {
            ((live.levels[i] * 100. - 90. + 72.) / 72.).clamp(0., 1.)
        };
        let grow = kb(t, 0.12 + i as f32 * 0.012, 0.8).max(0.);
        let len = reach * (0.08 + 0.92 * lv) * grow;
        if len < 1. {
            continue;
        }
        let col = if lv > 0.72 {
            ink.spark
        } else if lv > 0.42 {
            wh.opacity(0.92)
        } else {
            wh.opacity(0.5)
        };
        for side in [1f32, -1.] {
            let ang = -PI / 2. + side * u * PI;
            let d = r0 + 7. + len / 2.;
            paint(w, &[turned((c.0 + d * ang.cos(), c.1 + d * ang.sin()), len, thick, thick / 2., ang)], col);
        }
    }
    let kc = kb(t, 0.05, 0.8).max(0.);
    let loud = live.loud.unwrap_or(0.);
    disc(w, c, r0 * (0.86 + 0.12 * loud) * kc, wh.opacity(0.1));
    ring(w, c, r0 * 0.62 * kc, 2., wh.opacity(0.28));
    if loud > 0.01 {
        let sweep = TAU * loud * k(t, 0.3, 1.);
        line(w, &arc(c, r0 * 0.62 * kc, -PI / 2., -PI / 2. + sweep), false, 3., ink.spark);
    }
    disc(w, c, r0 * 0.2 * kc, ink.spark);
}

/// The EQ's composite response over a dashed zero line, with its active bands.
fn curve(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P, live: &Live) {
    let wh = white();
    let (x0, pw) = (a.x + 8. + tilt.0 * 8., a.w - 16.);
    let mid = a.y + a.h * 0.5 + tilt.1 * 5.;
    let scale = a.h * 0.42 / 15.;
    let kg = k(t, 0., 0.7);
    for f in [100., 1000., 10000.] {
        let x = x0 + freq_to_log_ratio(f) as f32 * pw;
        dashed(w, &[(x, a.y + 6.), (x, a.y + a.h - 6.)], 1., 2., 5., wh.opacity(0.12 * kg));
    }
    dashed(w, &[(x0, mid), (x0 + pw * kg, mid)], 1.2, 4., 5., wh.opacity(0.34));
    let shape = k(t, 0.15, 1.);
    let y = |db: f32| mid - db.clamp(-15., 15.) * scale * shape;
    let pts: Vec<P> = live.curve.iter().map(|(x, db)| (x0 + x * pw, y(*db))).collect();
    if pts.len() >= 2 {
        let shown = (((pts.len() as f32) * k(t, 0.05, 1.2)).ceil() as usize).clamp(2, pts.len());
        let part = &pts[..shown];
        let mut body = part.to_vec();
        body.push((part[shown - 1].0, mid));
        body.push((part[0].0, mid));
        paint(w, &[body], wh.opacity(if live.eq_on { 0.15 } else { 0.07 }));
        line(w, part, false, 3., wh.opacity(if live.eq_on { 0.96 } else { 0.5 }));
    }
    for (j, (x, db, sel)) in live.bands.iter().enumerate() {
        let kp = kb(t, 0.55 + j as f32 * 0.05, 0.6).max(0.);
        if kp <= 0.01 {
            continue;
        }
        let p = (x0 + x * pw, y(*db));
        line(w, &[(p.0, mid), p], false, 1.5, wh.opacity(0.32 * kp.min(1.)));
        if *sel {
            ring(w, p, 11. * kp, 2., ink.spark.opacity(0.6));
            disc(w, p, 6. * kp, ink.spark);
        } else {
            disc(w, p, 5. * kp, wh);
            disc(w, p, 2.2 * kp, ink.field);
        }
    }
}

/// The chain as a line with a station per node; a pulse runs along it when the page opens.
fn line_map(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P, live: &Live) {
    let wh = white();
    let xa = a.x + 14. + tilt.0 * 6.;
    let xb = a.x + a.w - 14. + tilt.0 * 10.;
    let mid = a.y + a.h * 0.5 + tilt.1 * 5.;
    let amp = a.h * 0.2;
    let at = |u: f32| (xa + (xb - xa) * u, mid - amp * (u * TAU).sin());
    let track: Vec<P> = (0..=80).map(|i| at(i as f32 / 80.)).collect();
    let shown = ((80. * k(t, 0., 1.)).ceil() as usize).clamp(1, 80) + 1;
    line(w, &track, false, 9., wh.opacity(0.12));
    line(w, &track[..shown], false, 3., wh.opacity(0.78));
    let ks = kb(t, 0., 0.6).max(0.);
    let s = at(0.);
    disc(w, s, 10. * ks, ink.field);
    ring(w, s, 8. * ks, 3., wh);
    let ke = kb(t, 0.8, 0.6).max(0.);
    let e = at(1.);
    disc(w, e, 11. * ke, ink.spark);
    disc(w, e, 4. * ke, ink.field);
    let n = live.stations.len();
    let r = ((xb - xa) / (n.max(1) as f32 * 4.)).clamp(7., 15.);
    for (i, st) in live.stations.iter().enumerate() {
        let kp = kb(t, 0.3 + i as f32 * 0.07, 0.6).max(0.);
        if kp <= 0.01 {
            continue;
        }
        let p = at(0.12 + 0.76 * (i as f32 + 0.5) / n as f32);
        let rr = r * kp;
        if st.selected {
            ring(w, p, rr + 6., 2., ink.spark);
        }
        disc(w, p, rr + 1., ink.field);
        if st.processing {
            disc(w, p, rr, wh);
        } else if st.enabled {
            disc(w, p, rr, wh.opacity(0.5));
        } else {
            ring(w, p, rr - 1.5, 3., wh.opacity(0.55));
        }
    }
    let pu = (t - 0.5) / 1.3;
    if (0. ..1.).contains(&pu) {
        let p = at(cubic_io(pu));
        let fade = (1. - pu).min(pu * 4.).clamp(0., 1.);
        disc(w, p, 10., ink.spark.opacity(0.28 * fade));
        disc(w, p, 4.5, ink.spark.opacity(fade));
    }
}

/// Sparse source samples, the resampler, and the dense wave it sends out under a dashed ceiling
/// the headroom keeps it away from.
fn upsample(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P, live: &Live) {
    let wh = white();
    let mid = a.y + a.h * 0.5 + tilt.1 * 5.;
    let amp = a.h * 0.36;
    let ox = tilt.0 * 8.;
    let (ax0, ax1) = (a.x + ox + 4., a.x + a.w * 0.3 + ox);
    let (cx0, cx1) = (a.x + a.w * 0.64 + ox, a.x + a.w + ox - 4.);
    let wave = |u: f32| (u * TAU * 1.25).sin();
    let kz = k(t, 0., 0.7);
    line(w, &[(ax0, mid), (ax0 + (ax1 - ax0) * kz, mid)], false, 1., wh.opacity(0.3));
    for j in 0..8 {
        let u = j as f32 / 7.;
        let x = ax0 + u * (ax1 - ax0);
        let kp = k(t, 0.1 + j as f32 * 0.05, 0.6);
        let v = wave(u) * amp * 0.86 * kp;
        line(w, &[(x, mid), (x, mid - v)], false, 2., wh.opacity(0.55));
        disc(w, (x, mid - v), 4. * kp, wh);
    }

    let kq = kb(t, 0.45, 0.7).max(0.);
    let bc = (a.x + a.w * 0.47 + ox * 1.3, mid);
    let (bw, bh) = (a.w * 0.12 * kq, a.h * 0.54 * kq);
    if bw > 2. {
        paint(w, &[rrect(bc.0 - bw / 2., bc.1 - bh / 2., bw, bh, bw.min(bh) / 2.)], wh.opacity(0.16));
        for (i, hh) in [0.32f32, 0.58, 0.86].iter().enumerate() {
            let x = bc.0 - bw * 0.22 + i as f32 * bw * 0.22;
            let foot = bc.1 + bh * 0.2;
            line(w, &[(x, foot), (x, foot - bh * 0.42 * hh)], false, 2.5, if i == 2 { ink.spark } else { wh.opacity(0.85) });
        }
    }
    let kc = k(t, 0.4, 0.6);
    for (from, to) in [(ax1 + 12., bc.0 - bw / 2. - 10.), (bc.0 + bw / 2. + 10., cx0 - 12.)] {
        if to - from > 10. && kc > 0.01 {
            let end = from + (to - from) * kc;
            line(w, &[(from, mid), (end - 4., mid)], false, 1.5, wh.opacity(0.4));
            arrow_head(w, (end, mid), (1., 0.), 7., wh.opacity(0.65));
        }
    }

    let ceiling = amp * 0.92;
    let kd = k(t, 0.7, 1.);
    for s in [-1f32, 1.] {
        dashed(w, &[(cx0, mid - s * ceiling), (cx0 + (cx1 - cx0) * kd, mid - s * ceiling)], 1.5, 4., 4., ink.spark.opacity(0.85));
    }
    let n = ((8. * live.ratio).round() as usize).clamp(8, 32);
    for j in 0..n {
        let u = j as f32 / (n - 1) as f32;
        if u > kd {
            break;
        }
        let x = cx0 + u * (cx1 - cx0);
        line(w, &[(x, mid), (x, mid - wave(u) * ceiling * live.gain)], false, 1.5, wh.opacity(0.3));
    }
    let pts: Vec<P> = (0..=64)
        .map(|i| i as f32 / 64.)
        .take_while(|u| *u <= kd + 1e-3)
        .map(|u| (cx0 + u * (cx1 - cx0), mid - wave(u) * ceiling * live.gain))
        .collect();
    line(w, &pts, false, 2.5, wh.opacity(0.95));
}

/// A fanned hand of cards: a recording, a plug-in's dial, and an impulse response on top.
fn hand(w: &mut Window, a: &Area, ink: Ink, t: f32, tilt: P) {
    let wh = white();
    let ch = (a.h * 0.84).min(a.w * 0.6);
    let cw = ch * 0.76;
    let c = (a.x + a.w * 0.5, a.y + a.h * 0.5);
    // (offset x in card widths, offset y in card heights, turn, parallax)
    let cards = [(-0.64f32, 0.05f32, -0.24f32, 5f32), (0.62, 0.03, 0.2, 8.), (0., -0.02, 0., 12.)];
    for (i, (dx, dy, turn, par)) in cards.iter().enumerate() {
        let kk = kb(t, 0.1 + i as f32 * 0.12, 0.8);
        let ka = k(t, 0.1 + i as f32 * 0.12, 0.5);
        if ka <= 0.01 {
            continue;
        }
        let centre = (c.0 + dx * cw * kk + tilt.0 * par, c.1 + dy * ch * kk + tilt.1 * par * 0.6 + (1. - ka) * 16.);
        let angle = turn * kk + if i < 2 { tilt.0 * 0.03 * (i as f32 * 2. - 1.) } else { 0. };
        let (sn, co) = angle.sin_cos();
        let at = |lx: f32, ly: f32| (centre.0 + lx * co - ly * sn, centre.1 + lx * sn + ly * co);
        match i {
            0 => {
                paint(w, &[turned(centre, cw, ch, 18., angle)], wh.opacity(0.13 * ka));
                for row in 0..3 {
                    let ly = -ch * 0.2 + row as f32 * ch * 0.2;
                    let pts: Vec<P> = (0..=20)
                        .map(|j| {
                            let u = j as f32 / 20.;
                            at(-cw * 0.3 + u * cw * 0.6, ly + (u * TAU * 1.5 + row as f32).sin() * ch * 0.04)
                        })
                        .collect();
                    line(w, &pts, false, 2., wh.opacity(0.42 * ka));
                }
            }
            1 => {
                paint(w, &[turned(centre, cw, ch, 18., angle)], wh.opacity(0.22 * ka));
                let kc = at(0., -ch * 0.08);
                let r = cw * 0.24;
                let start = PI * 0.75 + angle;
                let to = start + PI * 1.5 * 0.68 * k(t, 0.5, 1.);
                ring(w, kc, r, 3., wh.opacity(0.32 * ka));
                line(w, &arc(kc, r, start, to), false, 3., ink.spark.opacity(ka));
                line(w, &[kc, (kc.0 + r * 0.62 * to.cos(), kc.1 + r * 0.62 * to.sin())], false, 3., wh.opacity(0.92 * ka));
                disc(w, kc, 4., wh.opacity(ka));
                for j in 0..2 {
                    paint(w, &[turned(at(0., ch * 0.27 + j as f32 * ch * 0.1), cw * (0.5 - j as f32 * 0.16), 6., 3., angle)], wh.opacity(0.36 * ka));
                }
            }
            _ => {
                paint(w, &[turned(centre, cw, ch, 18., 0.)], wh.opacity(0.95 * ka));
                let left = centre.0 - cw / 2. + cw * 0.14;
                let top = centre.1 - ch / 2. + ch * 0.14;
                bar(w, left, top, cw * 0.42, 7., ink.field.opacity(0.85 * ka));
                bar(w, left, top + 14., cw * 0.26, 5., ink.field.opacity(0.3 * ka));
                let base = centre.1 + ch * 0.3;
                let span = cw * 0.72;
                line(w, &[(left, base), (left + span, base)], false, 1., ink.field.opacity(0.22 * ka));
                let kd = k(t, 0.55, 1.);
                let n = 16;
                for j in 0..n {
                    let u = j as f32 / (n - 1) as f32;
                    if u > kd {
                        break;
                    }
                    let jitter = 0.55 + 0.45 * (((j * 37 + 11) % 13) as f32 / 12.);
                    let hgt = (ch * 0.46 * (-u * 3.2).exp() * if j == 0 { 1. } else { jitter }).max(2.);
                    let x = left + u * span;
                    line(w, &[(x, base), (x, base - hgt)], false, 3., ink.field.opacity(ka * (1. - u * 0.55)));
                }
                let env: Vec<P> = (0..=30)
                    .map(|j| j as f32 / 30.)
                    .take_while(|u| *u <= kd)
                    .map(|u| (left + u * span, base - ch * 0.46 * (-u * 3.2).exp() - 4.))
                    .collect();
                dashed(w, &env, 1.2, 3., 3., ink.field.opacity(0.4 * ka));
            }
        }
    }
}
