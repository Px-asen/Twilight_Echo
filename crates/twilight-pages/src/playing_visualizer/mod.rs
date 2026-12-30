//! Native instrument panel from the playing page's audio-visualizer document.
mod analysis;
mod charts;
pub(super) mod handoff;
mod layout;
mod metadata;
mod tempo;
use super::{PlayingMusicAction as Action, PlayingMusicActions, PlayingMusicView};
use analysis::Analyzer;
use gpui::{
    AnyElement, BoxShadow, Context, Div, FontWeight, MouseButton, ObjectFit, Window, div, point,
    prelude::*, px, rgb, rgba,
};
use layout::{Plate, Rect};
pub use metadata::Technical;
use std::{
    sync::{Arc, OnceLock},
    time::Instant,
};

pub(super) struct Instrument {
    pub technical: Technical,
    pub occurrence: Option<String>,
    signal: Analyzer,
    origin: Instant,
    last: Instant,
    orbit: f32,
    tempo: tempo::Tempo,
    live_bpm: Option<f64>,
    suspend_until: f64,
}
impl Default for Instrument {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            technical: Default::default(),
            occurrence: None,
            signal: Default::default(),
            origin: now,
            last: now,
            orbit: 0.,
            tempo: Default::default(),
            live_bpm: None,
            suspend_until: 0.,
        }
    }
}
impl Instrument {
    pub fn readout(&self) -> (Option<f64>, &'static str, Option<f32>, Option<f32>) {
        let bpm = self.technical.metadata_bpm.and_then(tempo::normalize);
        let kind = if bpm.is_some() {
            "metadata"
        } else if self.live_bpm.is_some() {
            "live"
        } else {
            "analyzing"
        };
        (
            bpm.or(self.live_bpm),
            kind,
            self.signal.crest_db(),
            self.signal.level(),
        )
    }
    pub fn control(&mut self) {
        self.tempo.reset();
        self.signal.clear_smoothing();
        self.suspend_until = self.origin.elapsed().as_secs_f64() + 0.220;
    }
    pub fn raw_levels(&self)->(Option<f32>,Option<f32>,Option<f32>){self.signal.raw_levels()}
    pub fn has_signal(&self) -> bool {
        self.signal.active()
    }
    pub fn pause(&mut self) {
        self.tempo.reset();
        self.signal.freeze();
        self.last = Instant::now()
    }
    pub fn stop(&mut self) {
        self.tempo.reset();
        self.live_bpm = None;
        self.signal.clear();
        self.last = Instant::now()
    }
    pub fn ingest(
        &mut self,
        rate: u32,
        bars: &[f64],
        wave: &[f64],
        peak: f64,
        rms: f64,
        lufs: Option<f64>,
    ) {
        let now = self.origin.elapsed().as_secs_f64();
        if now < self.suspend_until {
            return;
        }
        self.signal.ingest(now, rate, bars, wave, peak, rms, lufs);
        if self.signal.active() {
            if let Some(b) = self.tempo.push(
                now * 1000.,
                self.signal.stabilized_bars(),
                wave,
                rms,
                self.technical.metadata_bpm,
            ) {
                self.live_bpm = Some(b);
            }
        } else {
            self.tempo.reset();
        }
    }
}
const GREY: u32 = 0x5f6168;
const MUTED: u32 = 0x8f9199;
const DARK: u32 = 0x121212;
const RED: u32 = 0xff3b30;
fn pos(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
}
fn label(value: impl Into<String>, font: f32, color: u32, weight: u16) -> Div {
    div()
        .text_size(px(font))
        .line_height(px(font * 1.40))
        .font_weight(FontWeight(weight as f32))
        .text_color(rgb(color))
        .child(value.into())
}
fn at(r: Rect, value: impl Into<String>, font: f32, color: u32, weight: u16) -> Div {
    pos(r)
        .overflow_hidden()
        .child(label(value, font, color, weight))
}
pub(super) fn marker(id: &'static str) -> impl IntoElement {
    gpui::canvas(
        move |b, _, cx| twilight_ui::audit::record(id.into(), vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}
fn duration(t: f64) -> String {
    let n = t.max(0.) as u64;
    format!("{}:{:02}", n / 60, n % 60)
}
fn disk(r: Rect, color: u32) -> Div {
    pos(r).rounded_full().bg(rgb(color))
}
fn ring(r: Rect, c: u32) -> Div {
    pos(r).rounded_full().border_1().border_color(rgba(c))
}
fn control(
    id: &'static str,
    r: Rect,
    act: Action,
    actions: &PlayingMusicActions,
    icon: &'static str,
    main: bool,
) -> impl IntoElement {
    let a = actions.clone();
    pos(r)
        .id(id)
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(main, |d| {
            d.bg(rgb(0x1c1d22))
                .shadow(vec![BoxShadow {
                    color: rgba(0x0000002e).into(),
                    offset: point(px(0.), px(12.)),
                    blur_radius: px(28.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .hover(|d| d.bg(rgb(0x0b0c0f)))
        })
        .when(!main, |d| {
            d.border_1()
                .border_color(rgba(0x00000029))
                .hover(|d| d.bg(rgba(0x00000009)))
        })
        .child(transport_icon(
            icon,
            if main { 0xffffff } else { 0x17181c },
            if main { 32. } else { 34. },
        ))
        .child(marker(id))
        .on_click(move |_, _, _| a.dispatch(&act))
}
fn transport_icon(icon: &'static str, ink: u32, em: f32) -> AnyElement {
    gpui::canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            let polys: &[&[(f32, f32)]] = match icon {
                "prev" => &[
                    &[(11., 5.), (3., 12.), (11., 19.)],
                    &[(21., 5.), (13., 12.), (21., 19.)],
                ],
                "next" => &[
                    &[(3., 5.), (11., 12.), (3., 19.)],
                    &[(13., 5.), (21., 12.), (13., 19.)],
                ],
                "pause" => &[
                    &[(6., 5.), (10., 5.), (10., 19.), (6., 19.)],
                    &[(14., 5.), (18., 5.), (18., 19.), (14., 19.)],
                ],
                _ => &[&[(8., 5.), (19., 12.), (8., 19.)]],
            };
            for poly in polys {
                let mut p = gpui::PathBuilder::fill();
                for (i, (x, y)) in poly.iter().enumerate() {
                    let at = b.origin + point(px(x * em / 24.), px(y * em / 24.));
                    if i == 0 { p.move_to(at) } else { p.line_to(at) }
                }
                p.close();
                if let Ok(p) = p.build() {
                    w.paint_path(p, rgb(ink));
                }
            }
        },
    )
    .size(px(em))
    .into_any_element()
}
fn radar_image() -> gpui::ImageSource {
    static ASSET: OnceLock<Arc<gpui::Image>> = OnceLock::new();
    gpui::ImageSource::Image(
        ASSET
            .get_or_init(|| {
                Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Svg,
                    include_bytes!("radar.svg").to_vec(),
                ))
            })
            .clone(),
    )
}
fn corner(x: f32, y: f32, right: bool, bottom: bool) -> Div {
    pos(Rect::new(x, y, 16., 16.))
        .border_color(rgb(RED))
        .when(right, |v| v.border_r_2())
        .when(!right, |v| v.border_l_2())
        .when(bottom, |v| v.border_b_2())
        .when(!bottom, |v| v.border_t_2())
}
impl PlayingMusicView {
    pub(super) fn instrument_page(
        &mut self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let vp = window.viewport_size();
        let (w, h) = (vp.width.as_f32(), vp.height.as_f32());
        let p = Plate::fit(w, h);
        let m = &self.model;
        let moving = m.is_playing;
        let inst = &mut self.instrument;
        let now = Instant::now();
        if moving && self.stage.full_motion {
            inst.orbit += (now - inst.last).as_secs_f32().min(0.1)
        }
        inst.last = now;
        if moving {
            window.request_animation_frame()
        }
        let bars = *inst.signal.paint(inst.origin.elapsed().as_secs_f64());
        let info = &inst.technical;
        let mut root = div()
            .id("playing-music-page")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Arial")
            .text_color(rgb(DARK))
            .child(charts::grid());
        let d = p.radar.w;
        let (cx0, cy) = (p.radar.cx(), p.radar.cy());
        let ar = Rect::centered(cx0, cy, d * 1.6, d * 1.6);
        root = root.child(pos(ar).child(gpui::img(radar_image()).size_full()));
        let r = d * 0.704;
        let phi = inst.orbit * std::f32::consts::TAU / 44.;
        root = root.child(disk(
            Rect::centered(cx0 + r * phi.sin(), cy - r * phi.cos(), 6., 6.),
            RED,
        ));
        root = root.child(pos(ar).child(charts::time_ticks(r, inst.orbit)));
        let cover = p.cover;
        let mut sleeve = pos(cover).bg(rgb(0xd1d3d9)).shadow(vec![BoxShadow {
            color: rgba(0x00000014).into(),
            offset: point(px(0.), px(10.)),
            blur_radius: px(30.),
            spread_radius: px(0.),
            inset: false,
        }]);
        if let Some(url) = m.cover_url.as_deref() {
            sleeve = sleeve.child(
                gpui::img(twilight_ui::resolve_image_source(url))
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
        }
        root = root.child(sleeve.child(marker("vis-artwork")));
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let x = cover.x + if right { cover.w - 14. } else { -2. };
            let y = cover.y + if bottom { cover.h - 14. } else { -2. };
            root = root.child(corner(x, y, right, bottom))
        }
        let badge = Rect::new(
            cover.x + cover.w * 0.96 - 26.,
            cover.y + cover.h * 0.04,
            26.,
            26.,
        );
        root = root
            .child(ring(badge, 0xffffffc2).bg(rgba(0xffffff1a)))
            .child(ring(
                Rect::centered(badge.cx(), badge.cy(), 12., 12.),
                0xffffffd0,
            ));
        for (top, labels) in [(true, ["W", "20", "▲"]), (false, ["▼", "#09", "V"])] {
            let y = if top {
                p.radar.y - 5.
            } else {
                p.radar.y + d - 37.
            };
            for (i, t) in labels.iter().enumerate() {
                root = root.child(
                    at(
                        Rect::centered(cx0, y + 7. + i as f32 * 14., 52., 18.),
                        *t,
                        if i == 1 { 12. } else { 10. },
                        if *t == "▼" || *t == "▲" {
                            RED
                        } else {
                            GREY
                        },
                        600,
                    )
                    .text_center(),
                )
            }
        }
        root = root
            .child(
                at(
                    Rect::new(p.radar.x - 65., cy - 9., 53., 18.),
                    "N   270   •",
                    11.,
                    GREY,
                    600,
                )
                .text_right(),
            )
            .child(at(
                Rect::new(p.radar.x + d + 12., cy - 9., 38., 18.),
                "90   •",
                11.,
                GREY,
                600,
            ));
        let cr = p.controls;
        root = root
            .child(
                pos(Rect::centered(cr.cx(), cr.cy(), 480., 70.))
                    .border_1()
                    .border_color(rgba(0x00000007)),
            )
            .child(pos(Rect::centered(cr.cx(), cr.cy(), cr.w + 44., 1.)).bg(rgba(0x00000017)));
        for dia in [142., 94.] {
            root = root.child(ring(Rect::centered(cr.cx(), cr.cy(), dia, dia), 0x0000001b))
        }
        for n in 0..6 {
            let a = (n as f32 / 6. + inst.orbit / 22.) * std::f32::consts::TAU;
            let dia = if n % 2 == 0 { 6. } else { 4. };
            root = root.child(disk(
                Rect::centered(cr.cx() + 71. * a.sin(), cr.cy() - 71. * a.cos(), dia, dia),
                if n % 2 == 0 { RED } else { GREY },
            ))
        }
        for (i, (id, act, icon)) in [
            ("vis-prev", Action::PreviousTrack, "prev"),
            (
                "vis-play",
                Action::TogglePlayPause,
                if moving { "pause" } else { "play" },
            ),
            ("vis-next", Action::NextTrack, "next"),
        ]
        .into_iter()
        .enumerate()
        {
            root = root.child(control(
                id,
                p.transport[i],
                act,
                &self.actions,
                icon,
                i == 1,
            ))
        }
        let r = p.data;
        let (x, y, rw) = (r.x, r.y, r.w);
        let title = (w * 0.0305).clamp(38., 48.);
        let head_h = 74.2 + 2.1 * title;
        root = root
            .child(
                pos(Rect::new(x, y, rw, 16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).bg(rgb(RED)))
                    .child(label(
                        format!(
                            "From: {}",
                            if m.track_album.is_empty() {
                                "--"
                            } else {
                                &m.track_album
                            }
                        ),
                        11.,
                        GREY,
                        600,
                    ))
                    .child(div().w(px(32.)).h(px(1.)).bg(rgb(RED))),
            )
            .child(
                pos(Rect::new(x, y + 28., rw * 0.63, title * 2.1))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        label(m.track_title.to_uppercase(), title, DARK, 400)
                            .line_height(px(title * 1.05)),
                    ),
            )
            .child(at(
                Rect::new(x, y + 38. + title * 2.1, rw * 0.65, 14.),
                "By",
                10.,
                MUTED,
                600,
            ))
            .child(at(
                Rect::new(x, y + 53.5 + title * 2.1, rw * 0.65, 25.),
                m.track_artist.clone(),
                18.,
                GREY,
                400,
            ))
            .child(
                at(
                    Rect::new(x + rw * 0.55, y + 52., rw * 0.45, 18.),
                    "Quality",
                    11.,
                    MUTED,
                    600,
                )
                .text_right(),
            )
            .child(
                at(
                    Rect::new(x + rw * 0.52, y + 72., rw * 0.48, 20.),
                    info.quality(),
                    12.,
                    GREY,
                    500,
                )
                .text_right(),
            );
        let sy = y + head_h + 16.;
        root = root.child(pos(Rect::new(x, sy, rw, 1.5)).bg(rgba(0x0000002e)));
        let bpm = inst.readout().0;
        let beats = bpm.map_or_else(
            || "--".to_string(),
            |b| format!("{:.1}", b).trim_end_matches(".0").to_owned(),
        );
        for (i, (name, value)) in [
            ("BPM", beats),
            (
                "Source",
                if info.source.is_empty() {
                    "--".into()
                } else {
                    info.source.to_uppercase()
                },
            ),
            ("Duration", duration(m.duration_sec)),
        ]
        .into_iter()
        .enumerate()
        {
            let start = x + rw * i as f32 / 3.;
            let pad = if i == 0 { 0. } else { 24. };
            let width = rw / 3. - pad - 22.;
            if i > 0 {
                root = root.child(pos(Rect::new(start, sy + 17., 1., 50.)).bg(rgba(0x00000014)))
            }
            let mut body = pos(Rect::new(start + pad, sy + 17., width, 54.))
                .flex()
                .flex_col()
                .gap(px(10.));
            let number = label(
                value,
                if i == 2 { 23. } else { 18. },
                DARK,
                if i == 2 { 500 } else { 400 },
            );
            let number = if i == 0 && bpm.is_some() {
                let hint = if info.metadata_bpm.and_then(tempo::normalize).is_some() {
                    "Metadata BPM"
                } else {
                    "Live BPM"
                };
                number
                    .id("vis-bpm-value")
                    .tooltip(move |_, cx| cx.new(|_| TempoTip(hint)).into())
                    .into_any_element()
            } else {
                number.into_any_element()
            };
            let mut v = div().flex().items_center().gap(px(12.)).child(number);
            if i == 0 {
                let mut meter = div().flex().gap(px(2.0)).items_center();
                for j in 0..5 {
                    meter = meter.child(
                        div()
                            .w(px(14.))
                            .h(px(12.))
                            .border_1()
                            .border_color(rgba(0x00000026))
                            .when(bpm.is_some() && j < 4, |d| d.bg(rgba(0x0000000d))),
                    )
                }
                v = v.child(meter.child(div().ml(px(2.)).w(px(2.)).h(px(16.)).bg(rgb(RED))))
            }
            if i == 2 {
                body = body.items_end()
            }
            root = root.child(body.child(label(name, 10., MUTED, 600)).child(v));
        }
        let top = sy + 92.6667 - 6.;
        // Reserve the waveform, its time scale and both meters before sizing the plot.
        let wave_h = (h - top - 278.).clamp(32., 48.);
        let plot_h = (h - top - 40. - wave_h - 40. - 125.).clamp(70., 254.);
        let plot = Rect::new(x + 26., top + 18., rw - 26., plot_h);
        root = root
            .child(
                pos(plot)
                    .child(charts::spectrum(bars, inst.signal.sample_rate()))
                    .child(marker("vis-spectrum")),
            )
            .child(pos(Rect::new(x, plot.y + plot.h, rw, 2.)).bg(rgb(0x2b2b2b)));
        for (f, t) in charts::HZ {
            if let Some(u) = analysis::frequency_tick(f, inst.signal.sample_rate()) {
                let offset = (u * plot.w - 16.).clamp(0., (plot.w - 32.).max(0.));
                root = root.child(
                    at(
                        Rect::new(plot.x + offset, top - 1., 32., 16.),
                        t,
                        9.,
                        MUTED,
                        600,
                    )
                    .when(u == 0., |d| d.text_left())
                    .when(u > 0. && u < 1., |d| d.text_center())
                    .when(u == 1., |d| d.text_right()),
                )
            }
        }
        for i in 0..6 {
            let yy = plot.y + 5. + (plot.h - 10.) * i as f32 / 5. - 6.;
            root = root.child(
                at(
                    Rect::new(x, yy, 20., 15.),
                    format!("{}", -20 * i),
                    9.,
                    MUTED,
                    500,
                )
                .text_right(),
            )
        }
        let wave = Rect::new(x, plot.y + plot.h + 22., rw, wave_h);
        let time = m.position_sec;
        let total = m.duration_sec;
        let ux = if total > 0. {
            (time / total).clamp(0., 1.) as f32
        } else {
            0.
        };
        let here = wave.x + ux * wave.w;
        let action = self.actions.clone();
        root = root
            .child(
                pos(wave)
                    .id("vis-wave")
                    .cursor_pointer()
                    .bg(rgba(0x00000005))
                    .border_1()
                    .border_color(rgba(0x0000000d))
                    .child(charts::wave(inst.signal.waveform.clone()))
                    .child(marker("vis-wave"))
                    .on_mouse_down(MouseButton::Left, move |e, _, _| {
                        if total > 0. {
                            action.dispatch(&Action::SeekSeconds(
                                f64::from(
                                    ((e.position.x.as_f32() - wave.x) / wave.w.max(1.))
                                        .clamp(0., 1.),
                                ) * total,
                            ))
                        }
                    }),
            )
            .child(pos(Rect::new(here, wave.y, 2., wave.h)).bg(rgb(RED)))
            .child(
                pos(Rect::new(here - 17., wave.y - 24., 34., 19.))
                    .rounded(px(1.))
                    .bg(rgb(RED))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(label(duration(time), 11., 0xffffff, 600)),
            );
        for i in 0..=5 {
            let u = i as f32 / 5.;
            let xx = x + (rw - 38.) * u;
            root = root.child(
                at(
                    Rect::new(xx, wave.y + wave.h + 6., 38., 16.),
                    duration(total * i as f64 / 5.),
                    10.,
                    GREY,
                    500,
                )
                .when(i > 0 && i < 5, |d| d.text_center())
                .when(i == 5, |d| d.text_right()),
            )
        }
        let my = wave.y + wave.h + 40.;
        let (level_name, level_unit) = if inst.signal.using_rms() {
            ("RMS", "dBFS")
        } else {
            ("LOUDNESS*", "LUFS")
        };
        let level = inst.signal.level();
        let fill = level.map_or(0., |v| ((v + 40.) / 40.).clamp(0., 1.));
        for (lab, number, unit, fraction, off, span, pad) in [
            ("CREST FACTOR", inst.signal.crest_db(), "dB", inst.signal.crest_fill(), 0., 0.20, 15.),
            (level_name, level, level_unit, fill, 0.20, 0.28, 30.),
        ] {
            let sx = x + rw * off;
            let ww = rw * span - pad;
            root = root
                .child(at(Rect::new(sx, my + 12., ww, 16.), lab, 10., MUTED, 500))
                .child(
                    pos(Rect::new(sx, my + 29., ww, 37.4))
                        .flex()
                        .items_baseline()
                        .gap(px(4.))
                        .child(label(
                            number.map_or_else(|| "--".into(), |n| format!("{n:.1}")),
                            26.,
                            DARK,
                            400,
                        ))
                        .child(label(unit, 10., GREY, 500)),
                )
                .child(
                    pos(Rect::new(sx, my + 72., ww, 3.))
                        .bg(rgba(0x0000000f))
                        .child(div().h_full().w(px(ww * fraction)).bg(rgb(RED))),
                );
        }
        let meta = x + rw * 0.48;
        let ww = (rw * 0.52 - 21. - 24.) / 3.;
        root = root.child(pos(Rect::new(meta, my, 1., 70.)).bg(rgba(0x00000014)));
        for (i, (name, v)) in info.fields().into_iter().enumerate() {
            let xx = meta + 21. + (ww + 12.) * (i % 3) as f32;
            let yy = my + (i / 3) as f32 * 38.5;
            root = root
                .child(at(Rect::new(xx, yy, ww, 14.), name, 9., MUTED, 600))
                .child(at(Rect::new(xx, yy + 15.3, ww, 18.), v, 11., DARK, 600));
        }
        root = root
            .child(pos(Rect::new(x, my + 90.7, rw, 1.)).bg(rgba(0x0000000a)))
            .child(
                at(
                    Rect::new(x, my + 99.7, rw, 15.),
                    if inst.signal.using_rms() {
                        "Short-window peak minus RMS (0-15 dB)"
                    } else {
                        "Short-window peak minus RMS (0-15 dB)    *Estimated loudness"
                    },
                    9.,
                    MUTED,
                    400,
                )
                .italic(),
            );
        root
    }
}

struct TempoTip(&'static str);
impl gpui::Render for TempoTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(0x27282e))
            .rounded(px(4.))
            .px(px(7.))
            .py(px(4.))
            .child(label(self.0, 11., 0xffffff, 400))
    }
}
