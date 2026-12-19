use super::*;

impl AudioWorkspaceView {
    /// `总览` tab matching Electron `44_dsp_overview.png`:
    /// Direct status bar + 2-column Real-Time FFT Spectrum Analyzer + EBU R128 Loudness Meter
    /// + collapsible `常用调音` & `详细诊断` drawers.
    pub(super) fn render_overview_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale, window: &mut Window, cx: &mut App) -> gpui::Div {
        let model = &self.model;
        let ov = &model.overview;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let grid_c = pal.card_border;

        let rate_str = model
            .output_stage
            .actual_sample_rate_hz
            .map(|r| format!("{} kHz", r / 1000))
            .unwrap_or_else(|| "— kHz".to_string());

        let spectrum_state = window.use_keyed_state(format!("{}-overview-spectrum", self.id), cx, |_, _| eq_spectrum::Spectrum::default());
        let spectrum_frame = eq_spectrum::frame(&spectrum_state, &format!("{}-overview", self.id), model, ov.fft_enabled, window, cx);

        let spectrum_grid = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);
                for frac in [0.0_f32, 0.333, 0.667, 1.0] {
                    let y = bounds.origin.y + px(h * frac);
                    let mut pb = PathBuilder::stroke(px(0.8));
                    pb.move_to(point(bounds.origin.x, y));
                    pb.line_to(point(bounds.origin.x + px(w), y));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_c.opacity(0.45));
                    }
                }
                for freq in [
                    50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
                ] {
                    let x = bounds.origin.x + px(w * freq_to_log_ratio(freq) as f32);
                    let mut pb = PathBuilder::stroke(px(0.8));
                    pb.move_to(point(x, bounds.origin.y));
                    pb.line_to(point(x, bounds.origin.y + px(h)));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_c.opacity(0.35));
                    }
                }
                eq_spectrum::paint(win, bounds, &spectrum_frame, true, rgb(0x3b82f6).into());
            },
        )
        .size_full();

        let x_ticks: &[(f64, &str)] = &[
            (20.0, "20"),
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10000.0, "10k"),
            (20000.0, "20k"),
        ];
        let mut x_axis = div()
            .relative()
            .ml(px(28.0))
            .h(px(16.0))
            .text_size(px(10.0))
            .text_color(muted);
        for &(freq, label) in x_ticks {
            let ratio = freq_to_log_ratio(freq) as f32;
            let shift = if freq <= 21.0 {
                px(0.0)
            } else if freq >= 19_000.0 {
                px(-18.0)
            } else {
                px(-9.0)
            };
            x_axis = x_axis.child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::relative(ratio))
                    .ml(shift)
                    .child(label),
            );
        }

        let meter_row = |code: &'static str, lbl: &'static str, val_db: Option<f64>| {
            let ratio = val_db
                .map(|db| ((db.clamp(-60.0, 0.0) + 60.0) / 60.0) as f32)
                .unwrap_or(0.0);
            let val_txt = val_db
                .map(|db| format!("{db:.1}"))
                .unwrap_or_else(|| "—".into());
            let fill_c = if val_db.is_some_and(|db| db > -1.0) {
                rgb(0xef4444)
            } else {
                rgb(0x22c55e)
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(36.0))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(code),
                        )
                        .child(div().text_size(px(9.5)).text_color(muted).child(lbl)),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(4.5))
                        .rounded_full()
                        .bg(rgba(0xffffff12))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded_full()
                                .bg(fill_c),
                        ),
                )
                .child(
                    div()
                        .w(px(34.0))
                        .text_size(px(10.5))
                        .text_color(muted)
                        .child(val_txt),
                )
        };

        let next_fft_size = match ov.fft_size {
            2048 => 4096,
            4096 => 8192,
            _ => 2048,
        };
        let on_ov_refresh = self.actions.on_overview_op.clone();
        let on_ov_fft = self.actions.on_overview_op.clone();
        let on_ov_size = self.actions.on_overview_op.clone();
        let on_ov_peak = self.actions.on_overview_op.clone();
        let on_ov_pause = self.actions.on_overview_op.clone();
        let on_ov_tune = self.actions.on_overview_op.clone();
        let on_ov_diag = self.actions.on_overview_op.clone();
        let fft_on = ov.fft_enabled;
        let peak_on = ov.peak_hold;
        let paused = ov.paused;

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .pt(px(12.0))
            .child(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    // Top status bar (`● DSP 正在处理` | `处理耗时 x ms | 输出延迟 y ms | ↻`)
                    .child(
                        div()
                            .w_full()
                            .h(px(40.0))
                            .px(px(18.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().size(px(6.0)).rounded_full().bg(
                                        if model.dsp_enabled && !model.direct_mode {
                                            rgb(0x22c55e)
                                        } else {
                                            muted.opacity(0.65)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(if model.dsp_enabled && !model.direct_mode {
                                                crate::l(locale, "DSP 正在处理", "DSP Active")
                                            } else {
                                                crate::l(locale, "Direct 直通中", "Direct Bypass")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Process  {} ms",
                                            ov.process_ms_label()
                                        )
                                    } else {
                                        format!(
                                            "处理耗时  {} ms",
                                            ov.process_ms_label()
                                        )
                                    })
                                    .child(div().text_color(muted.opacity(0.35)).child("|"))
                                    .child(if locale.is_en() {
                                        format!(
                                            "Output latency  {} ms",
                                            model.output_stage.output_latency_ms
                                                .map(|v| format!("{v:.1}"))
                                                .unwrap_or_else(|| "—".into())
                                        )
                                    } else {
                                        format!(
                                            "输出延迟  {} ms",
                                            model.output_stage.output_latency_ms
                                                .map(|v| format!("{v:.1}"))
                                                .unwrap_or_else(|| "—".into())
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(ElementId::Name(SharedString::from(format!(
                                                "{}-ov-refresh",
                                                self.id
                                            ))))
                                            .cursor_pointer()
                                            .text_size(px(13.0))
                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                if let Some(cb) = &on_ov_refresh {
                                                    cb(DspOverviewOp::Refresh, w, a);
                                                }
                                            })
                                            .child("↻"),
                                    ),
                            ),
                    )
                    // Main split: FFT spectrum analyzer (left) + EBU R128 loudness meter (right)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .p(px(18.0))
                                    .border_r_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .size(px(5.5))
                                                            .rounded_full()
                                                            .bg(if fft_on && !ov.spectrum_db.is_empty() {
                                                                rgb(0x22c55e)
                                                            } else {
                                                                muted.opacity(0.65)
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(crate::l(locale, "频谱", "Spectrum")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child(format!(
                                                                "20 Hz – 20 kHz · {rate_str}"
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-fft",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .cursor_pointer()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_fft {
                                                                    cb(DspOverviewOp::ToggleFft(!fft_on), w, a);
                                                                }
                                                            })
                                                            .child(
                                                                div()
                                                                    .w(px(24.0))
                                                                    .h(px(13.0))
                                                                    .rounded_full()
                                                                    .bg(if fft_on { rgb(0xffffff) } else { rgba(0xffffff22) })
                                                                    .px(px(2.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .when(fft_on, |el| el.justify_end())
                                                                    .child(
                                                                        div()
                                                                            .size(px(9.0))
                                                                            .rounded_full()
                                                                            .bg(rgb(0x0f172a)),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(if fft_on { ink } else { muted })
                                                                    .child("FFT"),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-fftsz",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(ink)
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_size {
                                                                    cb(DspOverviewOp::SetFftSize(next_fft_size), w, a);
                                                                }
                                                            })
                                                            .child(if locale.is_en() {
                                                                format!("{} pts  ⌄", ov.fft_size)
                                                            } else {
                                                                format!("{} 点  ⌄", ov.fft_size)
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-peak",
                                                                self.id
                                                            ))))
                                                            .h(px(28.0))
                                                            .px(px(10.0))
                                                            .rounded(px(7.0))
                                                            .bg(if peak_on { rgba(0x3b82f624) } else { subtle_bg })
                                                            .border_1()
                                                            .border_color(if peak_on { rgb(0x3b82f6) } else { border_c })
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .text_size(px(11.0))
                                                            .text_color(if peak_on { ink } else { muted })
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_peak {
                                                                    cb(DspOverviewOp::TogglePeakHold(!peak_on), w, a);
                                                                }
                                                            })
                                                            .child(crate::l(locale, "峰值保持", "Peak hold")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-ov-pause",
                                                                self.id
                                                            ))))
                                                            .size(px(28.0))
                                                            .rounded(px(7.0))
                                                            .bg(if paused { rgba(0x3b82f624) } else { subtle_bg })
                                                            .border_1()
                                                            .border_color(if paused { rgb(0x3b82f6) } else { border_c })
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_size(px(10.5))
                                                            .text_color(if paused { ink } else { muted })
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some(cb) = &on_ov_pause {
                                                                    cb(DspOverviewOp::TogglePause(!paused), w, a);
                                                                }
                                                            })
                                                            .child(if paused { "▶" } else { "||" }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_stretch()
                                            .h(px(330.0))
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .pr(px(6.0))
                                                    .flex()
                                                    .flex_col()
                                                    .justify_between()
                                                    .items_end()
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child("0")
                                                    .child("-30")
                                                    .child("-60")
                                                    .child("-90"),
                                            )
                                            .child(
                                                div()
                                                    .relative()
                                                    .flex_1()
                                                    .h_full()
                                                    .child(spectrum_grid)
                                                    .when(!ov.fft_enabled || ov.spectrum_db.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .absolute()
                                                                .inset_0()
                                                                .flex()
                                                                .flex_col()
                                                                .items_center()
                                                                .justify_center()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    div()
                                                                        .text_size(px(13.0))
                                                                        .text_color(muted)
                                                                        .child(if ov.fft_enabled {
                                                                            crate::l(
                                                                                locale,
                                                                                "播放音乐，查看声音的实时轮廓",
                                                                                "Play music to view the live spectrum",
                                                                            )
                                                                        } else {
                                                                            crate::l(
                                                                                locale,
                                                                                "频谱分析已关闭",
                                                                                "Spectrum analyzer is off",
                                                                            )
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.0))
                                                                        .text_color(muted.opacity(0.72))
                                                                        .child(crate::l(
                                                                            locale,
                                                                            "对数频率 · 0 至 -90 dBFS",
                                                                            "Log frequency · 0 to -90 dBFS",
                                                                        )),
                                                                ),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(x_axis)
                                    .child(
                                        div()
                                            .pt(px(6.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(if paused {
                                                crate::l(locale, "频谱分析已暂停", "Spectrum analyzer paused")
                                            } else if !ov.spectrum_db.is_empty() {
                                                crate::l(locale, "实时频谱信号采集中", "Live spectrum active")
                                            } else {
                                                crate::l(locale, "等待音频信号", "Waiting for audio signal")
                                            })
                                            .child(if locale.is_en() {
                                                format!(
                                                    "Peak {}  ·  RMS {} dBFS",
                                                    ov.peak_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                    ov.rms_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                )
                                            } else {
                                                format!(
                                                    "峰值 {}  ·  RMS {} dBFS",
                                                    ov.peak_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                    ov.rms_db.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                                )
                                            }),
                                    ),
                            )
                            // Right EBU R128 Loudness Panel
                            .child(
                                div()
                                    .w(px(320.0))
                                    .flex_shrink_0()
                                    .p(px(18.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(18.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .size(px(5.5))
                                                    .rounded_full()
                                                    .bg(rgb(0x22c55e)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(crate::l(locale, "响度", "Loudness")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("EBU R128"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .text_size(px(28.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(
                                                        ov.lufs_integrated
                                                            .map(|v| format!("{v:.1}"))
                                                            .unwrap_or_else(|| "—".into()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child("LUFS"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "综合响度", "Integrated")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(12.0))
                                            .child(meter_row("M", crate::l(locale, "瞬时", "Momentary"), ov.lufs_momentary))
                                            .child(meter_row("S", crate::l(locale, "短时", "Short-term"), ov.lufs_short_term))
                                            .child(meter_row("TP", crate::l(locale, "真峰值", "True Peak"), ov.true_peak_db))
                                            .child(
                                                div()
                                                    .pl(px(46.0))
                                                    .pr(px(24.0))
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .text_size(px(9.5))
                                                    .text_color(muted)
                                                    .child("-60")
                                                    .child("-48")
                                                    .child("-36")
                                                    .child("-24")
                                                    .child("-12")
                                                    .child("0"),
                                            ),
                                    )
                                    .child(div().w_full().h(px(1.0)).bg(border_c))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "响度范围", "LRA")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(ov.lra_lu.map(|v| format!("{v:.1} LU")).unwrap_or_else(|| "—".into())),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(120.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "削波", "Clips")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(if ov.clip_count.is_some_and(|v| v > 0) {
                                                                rgb(0xef4444)
                                                            } else {
                                                                ink
                                                            })
                                                            .child(ov.clip_count.map(|v| v.to_string()).unwrap_or_else(|| "—".into())),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(11.0))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "声道相关性", "Correlation")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(ink)
                                                            .child(ov.correlation.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into())),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .relative()
                                                    .w_full()
                                                    .h(px(14.0))
                                                    .flex()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(3.0))
                                                            .rounded_full()
                                                            .bg(rgba(0xffffff18)),
                                                    )
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .left(gpui::relative(
                                                                ((ov.correlation.unwrap_or_default().clamp(-1.0, 1.0) + 1.0) * 0.5) as f32,
                                                            ))
                                                            .ml(px(-1.5))
                                                            .w(px(3.0))
                                                            .h(px(12.0))
                                                            .rounded_full()
                                                            .bg(rgb(0xffffff)),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    // Collapsible `常用调音` row
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ov-tune-hdr",
                                self.id
                            ))))
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ov_tune {
                                    cb(DspOverviewOp::ToggleQuickTuning, w, a);
                                }
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(crate::l(locale, "常用调音", "Quick Tuning")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "声场、音量与播放衔接 · 实时调节",
                                                "Soundfield, gain & transitions · live adjustment",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(if model.dsp_enabled && !model.direct_mode {
                                        crate::l(locale, "•  DSP 已激活", "•  DSP Active")
                                    } else {
                                        crate::l(locale, "•  DSP 已旁路", "•  DSP Bypassed")
                                    })
                                    .child(if ov.show_quick_tuning { "⌃" } else { "⌄" }),
                            ),
                    )
                    .when(ov.show_quick_tuning, |el| {
                        let on_preamp = self.actions.on_set_eq_preamp.clone();
                        let on_jump_rack = self.actions.on_select_tab.clone();
                        el.child(
                            div()
                                .px(px(18.0))
                                .pb(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(labeled_slider_row(
                                    format!("{}-ov-preamp", self.id),
                                    crate::l(locale, "均衡器前级增益", "EQ Preamp Gain"),
                                    "dB",
                                    model.eq_preamp_db,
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
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(if locale.is_en() {
                                            format!(
                                                "{} active nodes",
                                                model.nodes.iter().filter(|n| n.enabled).count()
                                            )
                                        } else {
                                            format!(
                                                "活跃节点 {} 个",
                                                model.nodes.iter().filter(|n| n.enabled).count()
                                            )
                                        })
                                        .child(
                                            BohrButton::new(
                                                format!("{}-ov-gorack", self.id),
                                                crate::l(
                                                    locale,
                                                    "打开效果链调节全部节点",
                                                    "Open DSP Rack for all nodes",
                                                ),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_jump_rack {
                                                        cb(AudioWorkspaceTab::DspRack, w, a);
                                                    }
                                                }),
                                        ),
                                ),
                        )
                    })
                    // Collapsible `详细诊断` row
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ov-diag-hdr",
                                self.id
                            ))))
                            .w_full()
                            .px(px(18.0))
                            .py(px(15.0))
                            .border_t_1()
                            .border_color(border_c)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ov_diag {
                                    cb(DspOverviewOp::ToggleDiagnostics, w, a);
                                }
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(crate::l(locale, "详细诊断", "Diagnostics")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "链路检查、节点耗时与引擎数据",
                                                "Chain checks, node timings & engine telemetry",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if ov.show_diagnostics { "⌃" } else { "⌄" }),
                            ),
                    )
                    .when(ov.show_diagnostics, |el| {
                        let mut box_el = div()
                            .px(px(18.0))
                            .pb(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "ACK revision: {} · Effective resampler: {}",
                                    model.ack_revision.map(|r| r.to_string()).unwrap_or_else(|| "—".into()),
                                    if model.output_stage.effective_resampler.is_empty() {
                                        model.output_stage.resampler_quality.localized_label(locale)
                                    } else {
                                        model.output_stage.effective_resampler.as_str()
                                    },
                                )
                            } else {
                                format!(
                                    "ACK 版本: {} · 有效重采样器: {}",
                                    model.ack_revision.map(|r| r.to_string()).unwrap_or_else(|| "—".into()),
                                    if model.output_stage.effective_resampler.is_empty() {
                                        model.output_stage.resampler_quality.label()
                                    } else {
                                        model.output_stage.effective_resampler.as_str()
                                    },
                                )
                            });
                        for (name, ms, active) in &ov.node_timings {
                            box_el = box_el.child(format!(
                                "• {name}: {} ({})",
                                ms.map(|v| format!("{v:.3} ms")).unwrap_or_else(|| "—".into()),
                                if *active {
                                    crate::l(locale, "活跃", "active")
                                } else {
                                    crate::l(locale, "旁路", "bypassed")
                                }
                            ));
                        }
                        el.child(box_el)
                    }),
            )
    }
}
