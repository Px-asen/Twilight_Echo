//! The overview page: engine figures, the live spectrum, loudness, and the two folds for quick
//! tuning and diagnostics.

use super::*;

const FREQ_TICKS: [(f64, &str); 10] = [
    (20., "20"),
    (50., "50"),
    (100., "100"),
    (200., "200"),
    (500., "500"),
    (1000., "1k"),
    (2000., "2k"),
    (5000., "5k"),
    (10000., "10k"),
    (20000., "20k"),
];

/// The header of a card that folds open, keeping the classic header's id and press behaviour.
#[allow(clippy::too_many_arguments)]
fn fold_header(
    k: &Kit,
    id: String,
    g: Glyph,
    title: &'static str,
    sub: &'static str,
    aside: Option<Div>,
    open: bool,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let audit = id.clone();
    div()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
        .id(key(id))
        .w_full()
        .flex()
        .items_center()
        .gap(px(14.))
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_expanded(open)
        .on_mouse_down(MouseButton::Left, move |_, w, cx| act(w, cx))
        .child(
            div()
                .size(px(40.))
                .flex_shrink_0()
                .rounded_full()
                .bg(if open { k.deep } else { k.tone })
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(g, 17., if open { white() } else { k.hue })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(title))
                .child(div().text_size(px(12.5)).text_color(k.muted).truncate().child(sub)),
        )
        .when_some(aside, |d, a| d.child(a))
        .child(
            div()
                .size(px(30.))
                .flex_shrink_0()
                .rounded_full()
                .bg(k.well)
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(if open { Glyph::ChevronUp } else { Glyph::ChevronDown }, 13., k.muted)),
        )
}

impl AudioWorkspaceView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nova_overview(
        &self,
        f: &Frame,
        k: &Kit,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
        spectrum: Option<&eq_spectrum::Frame>,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let m = &self.model;
        let ov = &m.overview;
        let en = locale.is_en();
        let narrow = w.viewport_size().width.as_f32() < 1120.;
        let live_dsp = m.dsp_enabled && !m.direct_mode;
        let dash = || "—".to_string();
        let op = &self.actions.on_overview_op;

        // Engine figures.
        let state_fg = if live_dsp { white() } else { k.ink };
        let state = div()
            .flex_shrink_0()
            .min_w(px(220.))
            .px(px(20.))
            .py(px(18.))
            .rounded(crate::nova::rad(24.))
            .bg(if live_dsp { k.deep } else { k.well })
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                div()
                    .size(px(40.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(if live_dsp { white().opacity(0.18) } else { k.hover })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph(if live_dsp { Glyph::Pulse } else { Glyph::Power }, 17., state_fg)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(12.5)).text_color(tint(state_fg, 0.72)).child(crate::l(locale, "引擎状态", "Engine")))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(state_fg)
                            .whitespace_nowrap()
                            .child(if !live_dsp {
                                crate::l(locale, "Direct 直通中", "Direct Bypass")
                            } else if ov.process_ms.is_some() {
                                crate::l(locale, "DSP 正在处理", "DSP Active")
                            } else {
                                crate::l(locale, "DSP 已启用", "DSP Enabled")
                            }),
                    ),
            );
        let tile = |el: Div| div().flex_1().min_w(px(150.)).px(px(20.)).py(px(16.)).rounded(crate::nova::rad(24.)).bg(k.card).shadow(lift(k.dark)).child(el);
        let latency = m.output_stage.output_latency_ms;
        let figures = [
            tile(figure(k, ov.process_ms_label(), "ms", crate::l(locale, "处理耗时", "Processing"))),
            tile(figure(k, latency.map(|v| format!("{v:.1}")).unwrap_or_else(dash), "ms", crate::l(locale, "输出延迟", "Output latency"))),
            tile(figure(
                k,
                format!(
                    "{} / {}",
                    ov.peak_db.map(|v| format!("{v:.1}")).unwrap_or_else(dash),
                    ov.rms_db.map(|v| format!("{v:.1}")).unwrap_or_else(dash)
                ),
                "dBFS",
                crate::l(locale, "峰值 / RMS", "Peak / RMS"),
            )),
        ];
        let mut strip = div().w_full().flex().flex_wrap().items_stretch().gap(px(14.)).child(rise(state, f.out(0.16, 0.7), f.travel(12.)));
        for (i, fig) in figures.into_iter().enumerate() {
            strip = strip.child(rise(fig, f.out(0.2 + i as f32 * 0.05, 0.7), f.travel(12.)).flex_1().min_w(px(150.)));
        }
        strip = strip.child(
            div().flex().items_center().child(
                Pill::icon(k, format!("{}-ov-refresh", self.id), Glyph::Refresh).tall().on_press(send(op, DspOverviewOp::Refresh)),
            ),
        );

        let spectrum_card = self.nova_spectrum(f, k, locale, spectrum);
        let loudness = self.nova_loudness(f, k, locale, w, cx);
        let split = div()
            .w_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .items_stretch()
            .gap(px(18.))
            .child(rise(spectrum_card, f.out(0.24, 0.8), f.travel(18.)).flex_1().min_w_0())
            .child(rise(loudness, f.out(0.3, 0.8), f.travel(18.)).when(!narrow, |d| d.w(px(340.)).flex_shrink_0()));

        // Quick tuning.
        let tune_open = ov.show_quick_tuning;
        let tune_f = reveal(format!("{}-nova-tune", self.id), tune_open, f, w, cx);
        let on_preamp = self.actions.on_set_eq_preamp.clone();
        let active_nodes = m.nodes.iter().filter(|n| n.enabled).count();
        let tune = card(k)
            .child(fold_header(
                k,
                format!("{}-ov-tune-hdr", self.id),
                Glyph::Sliders,
                crate::l(locale, "常用调音", "Quick Tuning"),
                crate::l(locale, "声场、音量与播放衔接 · 实时调节", "Soundfield, gain & transitions · live adjustment"),
                Some(chip(
                    k,
                    if live_dsp { crate::l(locale, "DSP 已激活", "DSP Active") } else { crate::l(locale, "DSP 已旁路", "DSP Bypassed") },
                    Some(if live_dsp { k.green } else { k.faint }),
                )),
                tune_open,
                send(op, DspOverviewOp::ToggleQuickTuning),
            ))
            .when(tune_open, |d| {
                d.child(rise(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .pt(px(4.))
                        .child(labeled_slider_row(
                            format!("{}-ov-preamp", self.id),
                            crate::l(locale, "均衡器前级增益", "EQ Preamp Gain"),
                            "dB",
                            m.eq_preamp_db,
                            -18.0,
                            18.0,
                            0.2,
                            false,
                            move |v, w, a| {
                                if let Some(cb) = &on_preamp {
                                    cb(v, w, a);
                                }
                            },
                            pal,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap(px(6.))
                                        .child(num(div()).text_size(px(crate::nova::title(22.))).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(active_nodes.to_string()))
                                        .child(div().text_size(px(13.)).text_color(k.muted).child(if en { "active nodes" } else { "个活跃节点" })),
                                )
                                .child(
                                    Pill::new(k, format!("{}-ov-gorack", self.id), crate::l(locale, "打开效果链调节全部节点", "Open DSP Rack for all nodes"))
                                        .trail(Glyph::Arrow)
                                        .look(Look::Lit)
                                        .on_click(send(&self.actions.on_select_tab, AudioWorkspaceTab::DspRack)),
                                ),
                        ),
                    tune_f.out(0., 0.55),
                    tune_f.travel(10.),
                ))
            });

        // Diagnostics.
        let diag_open = ov.show_diagnostics;
        let diag_f = reveal(format!("{}-nova-diag", self.id), diag_open, f, w, cx);
        let resampler = if m.output_stage.effective_resampler.is_empty() {
            if en { m.output_stage.resampler_quality.localized_label(locale) } else { m.output_stage.resampler_quality.label() }
        } else {
            m.output_stage.effective_resampler.as_str()
        };
        let ack = m.ack_revision.map(|r| r.to_string()).unwrap_or_else(dash);
        let slowest = ov.node_timings.iter().filter_map(|(_, ms, _)| *ms).fold(0.0f64, f64::max).max(1e-6);
        let mut timings = div().flex().flex_col().gap(px(12.));
        for (i, (name, ms, active)) in ov.node_timings.iter().enumerate() {
            let ratio = glide(format!("{}-nova-timing-{i}", self.id), (ms.unwrap_or_default() / slowest) as f32 * diag_f.out(0.1 + i as f32 * 0.04, 0.8), 0.4, f, w, cx);
            timings = timings.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(if *active { k.green } else { k.faint }))
                                    .child(div().text_size(px(13.5)).text_color(k.ink).truncate().child(name.clone()))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(k.muted)
                                            .child(if *active { crate::l(locale, "活跃", "active") } else { crate::l(locale, "旁路", "bypassed") }),
                                    ),
                            )
                            .child(num(div()).text_size(px(13.)).text_color(k.ink).whitespace_nowrap().child(ms.map(|v| format!("{v:.3} ms")).unwrap_or_else(dash))),
                    )
                    .child(meter(k, ratio, if *active { k.hue } else { k.faint }, 6.)),
            );
        }
        let diag = card(k)
            .child(fold_header(
                k,
                format!("{}-ov-diag-hdr", self.id),
                Glyph::Gauge,
                crate::l(locale, "详细诊断", "Diagnostics"),
                crate::l(locale, "链路检查、节点耗时与引擎数据", "Chain checks, node timings & engine telemetry"),
                None,
                diag_open,
                send(op, DspOverviewOp::ToggleDiagnostics),
            ))
            .when(diag_open, |d| {
                d.child(rise(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .pt(px(4.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(chip(k, if en { format!("ACK revision {ack}") } else { format!("ACK 版本 {ack}") }, Some(k.hue)))
                                .child(chip(k, if en { format!("Effective resampler: {resampler}") } else { format!("有效重采样器：{resampler}") }, None)),
                        )
                        .when(ov.node_timings.is_empty(), |d| d.child(caption(k, crate::l(locale, "暂无节点耗时数据。", "No node timings yet."))))
                        .child(timings),
                    diag_f.out(0., 0.55),
                    diag_f.travel(10.),
                ))
            });
        let folds = div()
            .w_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .items_start()
            .gap(px(18.))
            .child(rise(tune, f.out(0.36, 0.8), f.travel(16.)).flex_1().min_w_0())
            .child(rise(diag, f.out(0.4, 0.8), f.travel(16.)).flex_1().min_w_0());

        div().px(px(crate::nova::margin(28.))).flex().flex_col().gap(px(crate::nova::space(18.))).child(strip).child(split).child(folds)
    }

    /// The spectrum card: controls, the live curve on a quiet grid, and the analyser's state.
    fn nova_spectrum(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, spectrum: Option<&eq_spectrum::Frame>) -> Div {
        let m = &self.model;
        let ov = &m.overview;
        let en = locale.is_en();
        let op = &self.actions.on_overview_op;
        let rate = m.output_stage.actual_sample_rate_hz
            .or_else(|| (!ov.spectrum_db.is_empty()).then_some(ov.spectrum_sample_rate_hz))
            .map(|r| format!("{} kHz", r as f64 / 1000.))
            .unwrap_or_else(|| "— kHz".to_string());
        let next_fft_size = match ov.fft_size {
            2048 => 4096,
            4096 => 8192,
            _ => 2048,
        };
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                Pill::new(k, format!("{}-ov-fft", self.id), "FFT")
                    .glyph(Glyph::Wave)
                    .small()
                    .lit(ov.fft_enabled)
                    .on_press(send(op, DspOverviewOp::ToggleFft(!ov.fft_enabled))),
            )
            .child(
                Pill::new(k, format!("{}-ov-fftsz", self.id), if en { format!("{} pts", ov.fft_size) } else { format!("{} 点", ov.fft_size) })
                    .trail(Glyph::ChevronDown)
                    .small()
                    .on_press(send(op, DspOverviewOp::SetFftSize(next_fft_size))),
            )
            .child(
                Pill::new(k, format!("{}-ov-peak", self.id), crate::l(locale, "峰值保持", "Peak hold"))
                    .small()
                    .lit(ov.peak_hold)
                    .on_press(send(op, DspOverviewOp::TogglePeakHold(!ov.peak_hold))),
            )
            .child(
                Pill::icon(k, format!("{}-ov-pause", self.id), if ov.paused { Glyph::Play } else { Glyph::Pause })
                    .small()
                    .lit(ov.paused)
                    .on_press(send(op, DspOverviewOp::TogglePause(!ov.paused))),
            );

        let frame = spectrum.cloned();
        let (hue, line_c, peak_c) = (k.hue, k.line, k.hue.opacity(0.55));
        let draw = f.out(0.3, 1.1);
        let plot = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (x0, y0) = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (pw, ph) = (b.size.width.as_f32(), b.size.height.as_f32());
                for frac in [0., 1. / 3., 2. / 3., 1.] {
                    let y = y0 + ph * frac;
                    dashed(w, &[(x0, y), (x0 + pw * draw, y)], 1., 2., 4., line_c);
                }
                for (freq, _) in FREQ_TICKS.iter().skip(1).take(8) {
                    let x = x0 + pw * freq_to_log_ratio(*freq) as f32;
                    line(w, &[(x, y0), (x, y0 + ph * draw)], false, 1., tint(line_c, 0.6));
                }
                let Some(fr) = &frame else { return };
                if fr.levels.len() < 2 {
                    return;
                }
                let range = fr.range.max(1) as f32;
                let y = |level: f32| {
                    let db = level.clamp(0., 1.) * 100. - 90.;
                    let rel = 0.98 - ((db - (10. - range)) / range).clamp(0., 1.) * 0.86;
                    y0 + ph * ((rel - 0.206) / 0.774).clamp(0., 1.)
                };
                let pts = |vals: &[f32]| -> Vec<P> {
                    let n = (vals.len() - 1) as f32;
                    vals.iter().enumerate().map(|(i, v)| (x0 + pw * (i as f32 / n), y(*v))).collect()
                };
                let curve = pts(&fr.levels);
                let mut body = curve.clone();
                body.push((x0 + pw, y0 + ph));
                body.push((x0, y0 + ph));
                fill(
                    w,
                    &[body],
                    gpui::linear_gradient(180., gpui::linear_color_stop(hue.opacity(0.34), 0.), gpui::linear_color_stop(hue.opacity(0.02), 1.)),
                );
                line(w, &curve, false, 2., hue);
                if fr.peaks.len() >= 2 {
                    dashed(w, &pts(&fr.peaks), 1.2, 4., 3., peak_c);
                }
                if let Some((i, lv)) = fr.levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
                    && *lv > 0.12
                {
                    ring(w, curve[i], 8., 1.5, hue.opacity(0.4));
                    disc(w, curve[i], 3.5, hue);
                }
            },
        )
        .size_full();
        let quiet = !ov.fft_enabled || ov.spectrum_db.is_empty();
        let well = div()
            .relative()
            .flex_1()
            .h_full()
            .child(plot)
            .when(quiet, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .size(px(46.))
                                .rounded_full()
                                .bg(k.tone)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph(if ov.fft_enabled { Glyph::Play } else { Glyph::Wave }, 18., k.hue)),
                        )
                        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(k.ink).child(if ov.fft_enabled {
                            crate::l(locale, "播放音乐，查看声音的实时轮廓", "Play music to view the live spectrum")
                        } else {
                            crate::l(locale, "频谱分析已关闭", "Spectrum analyzer is off")
                        }))
                        .child(caption(k, crate::l(locale, "对数频率 · 0 至 -90 dBFS", "Log frequency · 0 to -90 dBFS"))),
                )
            });
        let mut y_axis = num(div()).w(px(30.)).h_full().pr(px(8.)).flex().flex_col().items_end().justify_between().text_size(px(11.)).text_color(k.faint);
        for v in ["0", "-30", "-60", "-90"] {
            y_axis = y_axis.child(v);
        }
        let mut x_axis = num(div()).relative().ml(px(30.)).h(px(16.)).text_size(px(11.)).text_color(k.faint);
        for (freq, label) in FREQ_TICKS {
            let shift = if freq <= 21. {
                0.
            } else if freq >= 19_000. {
                -20.
            } else {
                -9.
            };
            x_axis = x_axis.child(div().absolute().top_0().whitespace_nowrap().left(gpui::relative(freq_to_log_ratio(freq) as f32)).ml(px(shift)).child(label));
        }
        let (status, dot) = if ov.paused {
            (crate::l(locale, "频谱分析已暂停", "Spectrum analyzer paused"), k.amber)
        } else if !ov.spectrum_db.is_empty() {
            (crate::l(locale, "实时频谱信号采集中", "Live spectrum active"), k.green)
        } else {
            (crate::l(locale, "等待音频信号", "Waiting for audio signal"), k.faint)
        };
        let fmt = |v: Option<f64>| v.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into());
        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(dot))
                    .child(div().text_size(px(13.)).text_color(k.muted).child(status)),
            )
            .child(num(div()).text_size(px(13.)).text_color(k.muted).child(if en {
                format!("Peak {}  ·  RMS {} dBFS", fmt(ov.peak_db), fmt(ov.rms_db))
            } else {
                format!("峰值 {}  ·  RMS {} dBFS", fmt(ov.peak_db), fmt(ov.rms_db))
            }));
        card(k)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "频谱", "Spectrum"), Some(format!("20 Hz – 20 kHz · {rate}"))))
                    .child(controls),
            )
            .child(div().flex().h(px(290.)).child(y_axis).child(well))
            .child(x_axis)
            .child(footer)
    }

    /// Loudness: the integrated figure on a dial, the three meters, and range, clips and
    /// correlation.
    fn nova_loudness(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let ov = &self.model.overview;
        let ratio = |db: Option<f64>| db.map(|v| ((v.clamp(-60., 0.) + 60.) / 60.) as f32).unwrap_or(0.);
        let open = f.out(0.35, 1.);
        let g = glide(format!("{}-nova-lufs", self.id), ratio(ov.lufs_integrated), 0.6, f, w, cx) * open;
        let (hue, track, faint) = (k.hue, k.well, k.faint);
        let dial = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let c = (b.origin.x.as_f32() + b.size.width.as_f32() / 2., b.origin.y.as_f32() + b.size.height.as_f32() / 2.);
                let r = b.size.width.as_f32().min(b.size.height.as_f32()) / 2. - 8.;
                let (a0, sweep) = (PI * 0.75, PI * 1.5);
                line(w, &arc(c, r, a0, a0 + sweep), false, 9., track);
                for i in 0..=5 {
                    let a = a0 + sweep * i as f32 / 5.;
                    disc(w, (c.0 + (r - 16.) * a.cos(), c.1 + (r - 16.) * a.sin()), 1.6, faint);
                }
                if g > 0.004 {
                    let end = a0 + sweep * g;
                    line(w, &arc(c, r, a0, end), false, 9., hue);
                    let p = (c.0 + r * end.cos(), c.1 + r * end.sin());
                    disc(w, p, 7.5, hue);
                    disc(w, p, 3., white());
                }
            },
        )
        .absolute()
        .inset_0();
        let integrated = div()
            .relative()
            .size(px(176.))
            .mx_auto()
            .child(dial)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        num(div())
                            .text_size(px(36.))
                            .line_height(px(42.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(k.ink)
                            .child(ov.lufs_integrated.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into())),
                    )
                    .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(k.muted).child("LUFS"))
                    .child(div().mt(px(2.)).text_size(px(12.5)).text_color(k.faint).child(crate::l(locale, "综合响度", "Integrated"))),
            );
        let mut meters = div().flex().flex_col().gap(px(12.));
        for (code, label, val) in [
            ("M", crate::l(locale, "瞬时", "Momentary"), ov.lufs_momentary),
            ("S", crate::l(locale, "短时", "Short-term"), ov.lufs_short_term),
            ("TP", crate::l(locale, "真峰值", "True Peak"), ov.true_peak_db),
        ] {
            let r = glide(format!("{}-nova-meter-{code}", self.id), ratio(val), 0.25, f, w, cx) * open;
            let hot = val.is_some_and(|v| v > -1.);
            meters = meters.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(num(div()).w(px(24.)).text_size(px(13.)).font_weight(FontWeight::BOLD).text_color(if hot { k.red } else { k.ink }).child(code))
                    .child(div().w(px(52.)).text_size(px(12.5)).text_color(k.muted).whitespace_nowrap().child(label))
                    .child(div().flex_1().min_w_0().child(meter(k, r, if hot { k.red } else { k.hue }, 8.)))
                    .child(
                        num(div())
                            .w(px(44.))
                            .text_size(px(13.))
                            .text_color(k.ink)
                            .flex()
                            .justify_end()
                            .child(val.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into())),
                    ),
            );
        }
        let mut scale = num(div()).ml(px(96.)).mr(px(54.)).flex().justify_between().text_size(px(10.5)).text_color(k.faint);
        for v in ["-60", "-48", "-36", "-24", "-12", "0"] {
            scale = scale.child(v);
        }
        let corr = ov.correlation.unwrap_or_default().clamp(-1., 1.) as f32;
        let tile = |label: &'static str, value: String, unit: &'static str, color: Hsla| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(10.))
                .rounded(crate::nova::rad(16.))
                .bg(k.well)
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(12.)).text_color(k.muted).whitespace_nowrap().child(label))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(4.))
                        .child(num(div()).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(value))
                        .child(div().text_size(px(11.5)).text_color(k.muted).child(unit)),
                )
        };
        let corr_bar = div()
            .relative()
            .h(px(6.))
            .w_full()
            .rounded_full()
            .bg(k.well)
            .child(div().absolute().top(px(-2.)).left(gpui::relative(0.5)).w(px(2.)).h(px(10.)).bg(k.faint))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .rounded_full()
                    .bg(if corr < 0. { k.amber } else { k.hue })
                    .left(gpui::relative(0.5 + corr.min(0.) / 2.))
                    .w(gpui::relative(corr.abs() / 2.)),
            );
        card(k)
            .child(heading(k, crate::l(locale, "响度", "Loudness"), Some("EBU R128".into())))
            .child(integrated)
            .child(meters)
            .child(scale)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(tile(
                        crate::l(locale, "响度范围", "LRA"),
                        ov.lra_lu.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                        "LU",
                        k.ink,
                    ))
                    .child(tile(crate::l(locale, "削波", "Clips"), ov.clip_count.map(|v| v.to_string()).unwrap_or_else(|| "—".into()), "", if ov.clip_count.is_some_and(|v| v > 0) { k.red } else { k.ink })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(12.5)).text_color(k.muted).child(crate::l(locale, "声道相关性", "Correlation")))
                            .child(num(div()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(ov.correlation.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into()))),
                    )
                    .child(corr_bar),
            )
    }
}
