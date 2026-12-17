//! The output page: rate strategy as a ladder of bars, headroom as a gauge, and the device buffer
//! on an octave scale.

use super::*;

/// Octave stops on the buffer scale, 64 to 32768 frames.
const OCTAVES: [u32; 10] = [64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768];

/// Where `frames` sits on the octave scale, 0 to 1.
fn octave_pos(frames: u32) -> f32 {
    ((frames.clamp(64, 32768) as f32 / 64.).log2() / 9.).clamp(0., 1.)
}

impl AudioWorkspaceView {
    /// The draft bar shared by the output and library pages: draft state, the scene, history and
    /// save. `tag` keeps each page's classic ids (`out`, `lib`).
    pub(super) fn nova_draft_bar(&self, k: &Kit, locale: crate::UiLocale, tag: &str) -> Div {
        let m = &self.model;
        let a = &self.actions;
        let scene = m.scenes.iter().find(|s| s.id == m.selected_scene_id).map(|s| s.name.clone()).unwrap_or_else(|| "Default".to_string());
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .p(px(8.))
            .pl(px(20.))
            .rounded(crate::nova::rad(28.))
            .bg(k.card)
            .shadow(lift(k.dark))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(div().size(px(9.)).rounded_full().bg(if m.dirty { k.amber } else { k.green }))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(k.ink).whitespace_nowrap().child(if m.dirty {
                                crate::l(locale, "未保存更改", "Unsaved changes")
                            } else {
                                crate::l(locale, "已保存", "Saved")
                            })),
                    )
                    .child(div().w(px(1.)).h(px(18.)).bg(k.line))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(div().text_size(px(13.)).text_color(k.muted).whitespace_nowrap().child(crate::l(locale, "场景", "Scene")))
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).truncate().child(scene)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Pill::icon(k, format!("{}-{tag}-undo", self.id), Glyph::Undo).look(Look::Quiet).disabled(!m.can_undo).on_click(fire(&a.on_undo)))
                    .child(Pill::icon(k, format!("{}-{tag}-redo", self.id), Glyph::Redo).look(Look::Quiet).disabled(!m.can_redo).on_click(fire(&a.on_redo)))
                    .child(Pill::new(k, format!("{}-{tag}-revert", self.id), crate::l(locale, "还原", "Revert")).on_click(fire(&a.on_revert)))
                    .child(
                        Pill::new(k, format!("{}-{tag}-apply", self.id), crate::l(locale, "保存更改", "Save changes"))
                            .glyph(Glyph::Check)
                            .look(if m.dirty { Look::Solid } else { Look::Lit })
                            .on_click(fire(&a.on_apply)),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn nova_output(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let narrow = w.viewport_size().width.as_f32() < 1100.;
        let settings = self.nova_output_settings(f, k, pal, locale, w, cx);
        let headroom = self.nova_headroom(f, k, pal, locale, w, cx);
        let clamp = self.nova_clamp(f, k, locale, w, cx);
        let buffer = self.nova_buffer(f, k, pal, locale, w, cx);
        let side = div().flex().flex_col().gap(px(18.)).child(rise(headroom, f.out(0.3, 0.8), f.travel(16.))).child(rise(clamp, f.out(0.36, 0.8), f.travel(16.)));
        div()
            .px(px(crate::nova::margin(28.)))
            .flex()
            .flex_col()
            .gap(px(crate::nova::space(18.)))
            .child(rise(self.nova_draft_bar(k, locale, "out"), f.out(0.16, 0.7), f.travel(12.)))
            .child(
                div()
                    .w_full()
                    .flex()
                    .when(narrow, |d| d.flex_col())
                    .items_start()
                    .gap(px(18.))
                    .child(rise(settings, f.out(0.22, 0.8), f.travel(16.)).flex_1().min_w_0().when(narrow, |d| d.w_full()))
                    .child(side.when(!narrow, |d| d.w(px(380.)).flex_shrink_0()).when(narrow, |d| d.w_full())),
            )
            .child(rise(buffer, f.out(0.42, 0.8), f.travel(16.)))
    }

    /// Rate strategy, target rate, resampler quality, phase and dither.
    #[allow(clippy::too_many_arguments)]
    fn nova_output_settings(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let out = &m.output_stage;
        let a = &self.actions;
        let scene = m.scenes.iter().find(|s| s.id == m.selected_scene_id).map(|s| s.name.clone()).unwrap_or_else(|| "Default".to_string());
        let emit = |change: Rc<dyn Fn(&mut DspOutputStageModel)>| -> Act {
            let base = out.clone();
            let cb = a.on_update_output_stage.clone();
            Rc::new(move |w: &mut Window, cx: &mut App| {
                if let Some(cb) = &cb {
                    let mut next = base.clone();
                    change(&mut next);
                    cb(next, w, cx);
                }
            })
        };
        let section = |title: &'static str, note: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(title))
                .child(caption(k, note))
        };

        let modes = DspOutputTargetRateMode::ALL
            .iter()
            .map(|mode| {
                let mode = *mode;
                Seg {
                    id: format!("{}-out-mode-{}", self.id, mode.as_str()),
                    label: mode.localized_label(locale).into(),
                    act: emit(Rc::new(move |n: &mut DspOutputStageModel| n.target_rate_mode = mode)),
                }
            })
            .collect::<Vec<_>>();
        let mode_at = DspOutputTargetRateMode::ALL.iter().position(|mode| *mode == out.target_rate_mode);
        let modes = segmented(k, f, format!("{}-nova-out-mode", self.id), modes, mode_at, w, cx);

        let qualities = DspResamplerQuality::ALL
            .iter()
            .map(|q| {
                let q = *q;
                Seg {
                    id: format!("{}-out-qual-{}", self.id, q.as_str()),
                    label: q.localized_label(locale).into(),
                    act: emit(Rc::new(move |n: &mut DspOutputStageModel| n.resampler_quality = q)),
                }
            })
            .collect::<Vec<_>>();
        let quality_at = DspResamplerQuality::ALL.iter().position(|q| *q == out.resampler_quality);
        let qualities = segmented(k, f, format!("{}-nova-out-qual", self.id), qualities, quality_at, w, cx);

        // The rate ladder: one bar per rate, its height the rate itself.
        let follow = out.target_rate_mode == DspOutputTargetRateMode::Device;
        let fixed = out.target_rate_mode == DspOutputTargetRateMode::Fixed;
        let src = out.source_sample_rate_hz;
        let dev = out.actual_sample_rate_hz;
        let mut ladder = div().flex().items_end().gap(px(10.)).w_full();
        for (i, (hz, value)) in [(44_100_u32, "44.1"), (48_000, "48"), (88_200, "88.2"), (96_000, "96"), (176_400, "176.4"), (192_000, "192")].into_iter().enumerate() {
            let chosen = fixed && out.fixed_sample_rate_hz == hz;
            let s = glide(format!("{}-nova-sr-{hz}", self.id), if chosen { 1. } else { 0. }, 0.36, f, w, cx);
            let (hs, hv) = hover(format!("{}-nova-srh-{hz}", self.id), f, w, cx);
            let grow = f.out(0.3 + i as f32 * 0.05, 0.9);
            let tall = 26. + 70. * (hz as f32 / 192_000.) * grow;
            let mark = if src == Some(hz) {
                Some(crate::l(locale, "音源", "Source"))
            } else if dev == Some(hz) {
                Some(crate::l(locale, "设备", "Device"))
            } else {
                None
            };
            let id = format!("{}-out-sr-{hz}", self.id);
            let audit = id.clone();
            let act = emit(Rc::new(move |n: &mut DspOutputStageModel| {
                n.target_rate_mode = DspOutputTargetRateMode::Fixed;
                n.fixed_sample_rate_hz = hz;
            }));
            ladder = ladder.child(
                div()
                    .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                    .id(key(id))
                    .flex_1()
                    .min_w(px(44.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(format!("{value} kHz"))
                    .on_hover(track_hover(&hs))
                    .on_click(move |_, w, cx| act(w, cx))
                    .child(div().h(px(16.)).text_size(px(11.5)).text_color(k.hue).whitespace_nowrap().children(mark))
                    .child(
                        div()
                            .w_full()
                            .h(px(tall + 4. * hv))
                            .rounded(crate::nova::rad(12.))
                            .bg(mix(mix(k.well, k.hover, hv), k.deep, s))
                            .when(!chosen && src == Some(hz), |d| d.border_2().border_color(k.tone)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(2.))
                            .child(num(div()).text_size(px(15.)).font_weight(if chosen { FontWeight::BOLD } else { FontWeight::MEDIUM }).text_color(mix(k.ink, k.hue, s)).child(value))
                            .child(div().text_size(px(11.)).text_color(k.muted).child("kHz")),
                    ),
            );
        }
        let follow_tile = {
            let s = glide(format!("{}-nova-sr-dev", self.id), if follow { 1. } else { 0. }, 0.36, f, w, cx);
            let id = format!("{}-out-sr-dev", self.id);
            let audit = id.clone();
            let act = emit(Rc::new(|n: &mut DspOutputStageModel| n.target_rate_mode = DspOutputTargetRateMode::Device));
            div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                .id(key(id))
                .w(px(112.))
                .flex_shrink_0()
                .self_stretch()
                .p(px(14.))
                .rounded(crate::nova::rad(18.))
                .bg(mix(k.well, k.deep, s))
                .flex()
                .flex_col()
                .justify_between()
                .cursor_pointer()
                .hover(|st| st.opacity(0.9))
                .role(gpui::Role::Button)
                .aria_label(crate::l(locale, "跟随设备", "Follow device"))
                .on_click(move |_, w, cx| act(w, cx))
                .child(glyph(Glyph::Speaker, 20., mix(k.hue, white(), s)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(mix(k.ink, white(), s)).child(crate::l(locale, "跟随设备", "Follow device")))
                        .child(num(div()).text_size(px(12.)).text_color(mix(k.muted, white().opacity(0.8), s)).child(
                            dev.map(|hz| format!("{} kHz", hz as f64 / 1000.)).unwrap_or_else(|| "— kHz".into()),
                        )),
                )
        };

        let phase = labeled_select_row(
            format!("{}-out-phase", self.id),
            crate::l(locale, "滤波器相位响应", "Filter Phase Response"),
            crate::l(locale, "线性相位、中间相位或最小相位滤波特征", "Linear, intermediate, or minimum-phase filter characteristic"),
            out.resampler_phase.as_str(),
            DspResamplerPhase::ALL.iter().map(|p| SelectOption::new(p.as_str(), p.localized_label(locale))).collect(),
            m.open_dropdown.as_deref() == Some("out-phase"),
            false,
            {
                let on_tog = a.on_toggle_dropdown.clone();
                move |open, w, cx| {
                    if let Some(cb) = &on_tog {
                        cb(open.then(|| "out-phase".into()), w, cx);
                    }
                }
            },
            {
                let base = out.clone();
                let cb = a.on_update_output_stage.clone();
                move |v, w, cx| {
                    if let Some(phase) = DspResamplerPhase::ALL.iter().copied().find(|p| p.as_str() == v.as_ref())
                        && let Some(cb) = &cb
                    {
                        let mut next = base.clone();
                        next.resampler_phase = phase;
                        cb(next, w, cx);
                    }
                }
            },
            pal,
        );
        let dither = labeled_select_row(
            format!("{}-out-dither", self.id),
            crate::l(locale, "量化抖动 (Dither)", "Dither"),
            crate::l(locale, "降低 16-bit/24-bit 截断产生的量化失真", "Reduce quantization distortion when truncating to 16-bit/24-bit"),
            out.dither.as_str(),
            DspDitherMode::ALL.iter().map(|d| SelectOption::new(d.as_str(), d.localized_label(locale))).collect(),
            m.open_dropdown.as_deref() == Some("out-dither"),
            false,
            {
                let on_tog = a.on_toggle_dropdown.clone();
                move |open, w, cx| {
                    if let Some(cb) = &on_tog {
                        cb(open.then(|| "out-dither".into()), w, cx);
                    }
                }
            },
            {
                let base = out.clone();
                let cb = a.on_update_output_stage.clone();
                move |v, w, cx| {
                    if let Some(dither) = DspDitherMode::ALL.iter().copied().find(|d| d.as_str() == v.as_ref())
                        && let Some(cb) = &cb
                    {
                        let mut next = base.clone();
                        next.dither = dither;
                        cb(next, w, cx);
                    }
                }
            },
            pal,
        );

        card(k)
            .gap(px(24.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .min_w(px(220.))
                            .flex_1()
                            .child(heading(k, crate::l(locale, "场景输出设置", "Scene Output Settings"), None))
                            .child(caption(
                                k,
                                if locale.is_en() {
                                    format!("Belongs to scene \"{scene}\"; applied after saving changes.")
                                } else {
                                    format!("属于场景「{scene}」，保存更改后应用。")
                                },
                            )),
                    )
                    .child(chip(
                        k,
                        if m.dirty { crate::l(locale, "待保存", "Pending") } else { crate::l(locale, "已应用", "Applied") },
                        Some(if m.dirty { k.amber } else { k.green }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section(
                        crate::l(locale, "升频策略模式", "Upsampling Mode"),
                        crate::l(locale, "跟随设备，或选择固定频率、最高 PCM 与整数倍升频。", "Follow device, or pick a fixed rate, max PCM, or integer multiple."),
                    ))
                    .child(modes),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section(
                        crate::l(locale, "输出采样率", "Output Sample Rate"),
                        crate::l(locale, "默认跟随设备；固定后由 DSP 重采样到目标采样率。", "Follows device by default; when fixed, DSP resamples to the target rate."),
                    ))
                    .child(div().flex().items_end().gap(px(14.)).child(follow_tile).child(ladder)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section(
                        crate::l(locale, "重采样质量", "Resampler Quality"),
                        crate::l(locale, "仅在采样率改变时生效；更高质量需要更多计算资源。", "Applied only when sample rate changes; higher quality uses more CPU."),
                    ))
                    .child(qualities),
            )
            .child(div().h(px(1.)).w_full().bg(k.line))
            .child(div().flex().flex_col().gap(px(14.)).child(phase).child(dither))
    }

    /// Headroom: a switch, the amount, and a gauge of the space left above the signal.
    #[allow(clippy::too_many_arguments)]
    fn nova_headroom(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let out = &self.model.output_stage;
        let a = &self.actions;
        let on = out.headroom_enabled;
        let gain = if on { out.headroom_gain_db.clamp(-12., 0.) as f32 } else { 0. };
        let g = glide(format!("{}-nova-hr", self.id), gain, 0.5, f, w, cx);
        let grow = f.out(0.4, 1.);
        let top = 1. + g / 12.;
        let gauge_h = 148.;
        let mut scale = div().relative().h(px(gauge_h)).w(px(28.));
        for db in [0, -3, -6, -9, -12] {
            let y = gauge_h * (-(db as f32) / 12.) - 7.;
            scale = scale.child(num(div()).absolute().top(px(y)).left_0().text_size(px(11.)).text_color(k.faint).child(db.to_string()));
        }
        let gauge = div()
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .relative()
                    .w(px(46.))
                    .h(px(gauge_h))
                    .rounded(crate::nova::rad(14.))
                    .bg(k.well)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(gauge_h * top * grow))
                            .rounded(crate::nova::rad(14.))
                            .bg(gpui::linear_gradient(0., gpui::linear_color_stop(k.deep, 0.), gpui::linear_color_stop(mix(k.deep, k.spark, 0.55), 1.))),
                    )
                    .when(!on, |d| d.child(div().absolute().top(px(4.)).left(px(6.)).right(px(6.)).h(px(4.)).rounded_full().bg(k.red)))
                    .when(on && g < -0.05, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(gauge_h * (1. - top)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().w(px(18.)).h(px(2.)).rounded_full().bg(k.hue.opacity(0.5))),
                        )
                    }),
            )
            .child(scale);
        let id = format!("{}-out-headroom", self.id);
        let switch = toggle(
            k,
            f,
            id,
            on,
            false,
            {
                let base = out.clone();
                let cb = a.on_update_output_stage.clone();
                move |v, w, cx| {
                    if let Some(cb) = &cb {
                        let mut next = base.clone();
                        next.headroom_enabled = v;
                        cb(next, w, cx);
                    }
                }
            },
            w,
            cx,
        );
        let open = reveal(format!("{}-nova-hr-open", self.id), on, f, w, cx);
        card(k)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "Headroom 数字余量管理", "Digital Headroom"), None).flex_1())
                    .child(switch),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .child(gauge)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(5.))
                                    .child(num(div()).text_size(px(crate::nova::title(34.))).line_height(px(crate::nova::title(38.))).font_weight(FontWeight::SEMIBOLD).text_color(if on { k.hue } else { k.faint }).child(format!("{:.1}", if g.abs() < 0.05 { 0. } else { g })))
                                    .child(div().text_size(px(13.)).text_color(k.muted).child("dB")),
                            )
                            .child(caption(
                                k,
                                crate::l(
                                    locale,
                                    "在 DSP 与重采样前预留衰减余量（推荐 -3.0 dB），消除插值过冲削波 (ISP)。",
                                    "Reserve attenuation headroom before DSP and resampling (-3.0 dB recommended) to prevent inter-sample peak (ISP) clipping.",
                                ),
                            )),
                    ),
            )
            .when(on, |d| {
                let base = out.clone();
                let cb = a.on_update_output_stage.clone();
                d.child(rise(
                    labeled_slider_row(
                        format!("{}-out-hr-db", self.id),
                        crate::l(locale, "余量衰减幅度", "Headroom attenuation"),
                        "dB",
                        out.headroom_gain_db,
                        -12.0,
                        0.0,
                        0.5,
                        false,
                        move |v, w, cx| {
                            if let Some(cb) = &cb {
                                let mut next = base.clone();
                                next.headroom_gain_db = v;
                                cb(next, w, cx);
                            }
                        },
                        pal,
                    ),
                    open.out(0., 0.5),
                    open.travel(8.),
                ))
            })
    }

    /// The safety clamp, with the clips counted since the stage last reset.
    fn nova_clamp(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let out = &self.model.output_stage;
        let a = &self.actions;
        let switch = toggle(
            k,
            f,
            format!("{}-out-clamp", self.id),
            out.safety_clamp,
            false,
            {
                let base = out.clone();
                let cb = a.on_update_output_stage.clone();
                move |v, w, cx| {
                    if let Some(cb) = &cb {
                        let mut next = base.clone();
                        next.safety_clamp = v;
                        cb(next, w, cx);
                    }
                }
            },
            w,
            cx,
        );
        let clipping = out.clip_count.is_some_and(|v| v > 0);
        let clips = out.clip_count.map(|v| v.to_string()).unwrap_or_else(|| "—".into());
        card(k)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "安全限幅 (Safety Clamp)", "Safety Clamp"), None).flex_1())
                    .child(switch),
            )
            .child(caption(k, crate::l(locale, "将 PCM 输出限制在数字满幅范围内，防止削波。", "Clamp PCM output to digital full scale to prevent clipping.")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(crate::nova::rad(16.))
                    .bg(if clipping { k.red.opacity(0.08) } else { k.well })
                    .child(glyph(Glyph::Gauge, 16., if clipping { k.red } else { k.hue }))
                    .child(div().flex_1().text_size(px(13.)).text_color(k.muted).child(crate::l(locale, "削波计数", "Clip count")))
                    .child(num(div()).text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(if clipping { k.red } else { k.ink }).child(clips)),
            )
    }

    /// The device buffer: what the driver reports, the request on an octave scale, and apply.
    #[allow(clippy::too_many_arguments)]
    fn nova_buffer(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let out = &m.output_stage;
        let a = &self.actions;
        let en = locale.is_en();
        let req_buf = if m.requested_buffer_frames > 0 { m.requested_buffer_frames } else { out.requested_buffer_frames };
        let slider_val = if req_buf == 0 { 1024.0 } else { (req_buf as f64).clamp(64.0, 32768.0) };
        let auto = req_buf == 0;
        let actual = out.actual_buffer_frames.filter(|v| *v > 0);
        let want = if auto { actual.unwrap_or(1024) } else { req_buf };
        let pos = glide(format!("{}-nova-buf", self.id), octave_pos(want), 0.55, f, w, cx) * f.out(0.45, 1.1);
        let actual_pos = actual.map(octave_pos);

        // The octave scale: a filled track, stops you can pick, and the driver's actual value.
        let mut stops = div().relative().w_full().h(px(20.));
        for (i, n) in OCTAVES.iter().enumerate() {
            let at = i as f32 / 9.;
            let lit = !auto && req_buf == *n;
            let id = format!("{}-out-buf-oct-{n}", self.id);
            let cb = a.on_set_buffer_draft.clone();
            let frames = *n;
            stops = stops.child(
                div().absolute().top_0().left(gpui::relative(at)).w(px(0.)).child(
                    div()
                        .id(key(id))
                        .absolute()
                        .top_0()
                        .left(px(-26.))
                        .w(px(52.))
                        .h(px(20.))
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .rounded_full()
                        .hover(|s| s.bg(k.well))
                        .role(gpui::Role::Button)
                        .on_click(move |_, w, cx| {
                            if let Some(cb) = &cb {
                                cb(frames, w, cx);
                            }
                        })
                        .child(num(div()).text_size(px(11.5)).font_weight(if lit { FontWeight::BOLD } else { FontWeight::NORMAL }).text_color(if lit { k.hue } else { k.faint }).child(n.to_string())),
                ),
            );
        }
        let mut track = div()
            .relative()
            .w_full()
            .h(px(12.))
            .rounded_full()
            .bg(k.well)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(gpui::relative(pos.max(0.02)))
                    .rounded_full()
                    .bg(gpui::linear_gradient(90., gpui::linear_color_stop(k.tone, 0.), gpui::linear_color_stop(k.deep, 1.)))
                    .opacity(if auto { 0.5 } else { 1. }),
            );
        for i in 0..OCTAVES.len() {
            let at = i as f32 / 9.;
            track = track.child(div().absolute().top(px(4.)).left(gpui::relative(at)).w(px(0.)).child(div().absolute().left(px(-2.)).size(px(4.)).rounded_full().bg(if at <= pos { white().opacity(0.7) } else { k.faint.opacity(0.5) })));
        }
        track = track.child(div().absolute().top(px(-5.)).left(gpui::relative(pos)).w(px(0.)).child(div().absolute().left(px(-11.)).size(px(22.)).rounded_full().bg(white()).border_4().border_color(k.deep).shadow(plate_shadow(false))));
        let mut actual_row = div().relative().w_full().h(px(22.));
        if let (Some(p), Some(v)) = (actual_pos, actual) {
            actual_row = actual_row.child(
                div().absolute().top_0().left(gpui::relative(p)).w(px(0.)).child(
                    div()
                        .absolute()
                        .left(px(-60.))
                        .w(px(120.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(div().size(px(6.)).rounded_full().bg(k.green))
                        .child(num(div()).font_family(crate::nova::hei()).text_size(px(11.)).text_color(k.green).whitespace_nowrap().child(if en { format!("actual {v}") } else { format!("实际 {v}") })),
                ),
            );
        }

        let fig = |label: &'static str, value: String, unit: &'static str| figure(k, value, unit, label).flex_1().min_w(px(120.));
        let (buf_v, buf_u) = match actual {
            Some(v) => (v.to_string(), crate::l(locale, "帧", "frames")),
            None => (crate::l(locale, "未报告", "Unreported").to_string(), ""),
        };
        let latency = out.output_latency_ms.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into());
        let rate = out.actual_sample_rate_hz.map(|r| format!("{:.1}", r as f64 / 1000.0)).unwrap_or_else(|| "—".into());

        let on_tog_buf = a.on_toggle_dropdown.clone();
        let on_buf_draft = a.on_set_buffer_draft.clone();
        let select = BohrSelect::new(
            format!("{}-out-buf-sel", self.id),
            req_buf.to_string(),
            [
                ("0", crate::l(locale, "自动 · 由驱动决定", "Auto · Driver default")),
                ("128", crate::l(locale, "128 帧", "128 frames")),
                ("256", crate::l(locale, "256 帧", "256 frames")),
                ("512", crate::l(locale, "512 帧", "512 frames")),
                ("1024", crate::l(locale, "1024 帧", "1024 frames")),
                ("2048", crate::l(locale, "2048 帧", "2048 frames")),
                ("4096", crate::l(locale, "4096 帧", "4096 frames")),
                ("8192", crate::l(locale, "8192 帧", "8192 frames")),
            ]
            .into_iter()
            .map(|(id, lbl)| SelectOption::new(id, lbl))
            .collect(),
        )
        .flex_1()
        .open(m.open_dropdown.as_deref() == Some("out-buf"))
        .on_toggle(move |open, w, cx| {
            if let Some(cb) = &on_tog_buf {
                cb(open.then(|| "out-buf".into()), w, cx);
            }
        })
        .on_select({
            let cb = on_buf_draft.clone();
            move |val, w, cx| {
                if let Some(cb) = &cb
                    && let Ok(n) = val.parse::<u32>()
                {
                    cb(n, w, cx);
                }
            }
        });
        let slider = labeled_slider_row(
            format!("{}-out-buf-slider", self.id),
            crate::l(locale, "缓冲帧数调节", "Buffer Frame Adjustment"),
            crate::l(locale, "帧", "frames"),
            slider_val,
            64.0,
            32768.0,
            64.0,
            false,
            {
                let cb = on_buf_draft.clone();
                move |v, w, cx| {
                    if let Some(cb) = &cb {
                        cb(v.round() as u32, w, cx);
                    }
                }
            },
            pal,
        );
        let apply_cb = a.on_apply_buffer.clone();

        card(k)
            .gap(px(22.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(heading(k, crate::l(locale, "设备缓冲", "Device Buffer"), None))
                            .child(caption(k, crate::l(locale, "在响应速度与播放稳定性之间取得平衡。", "Balance responsiveness and playback stability."))),
                    )
                    .child(chip(k, crate::l(locale, "设备 · 立即应用", "Device · Immediate"), Some(k.green))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(14.))
                    .child(fig(crate::l(locale, "实际缓冲", "Actual Buffer"), buf_v, buf_u))
                    .child(fig(crate::l(locale, "输出延迟", "Output Latency"), latency, "ms"))
                    .child(fig(crate::l(locale, "设备采样率", "Device Rate"), rate, "kHz")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(26.))
                    .child(stops)
                    .child(track)
                    .child(actual_row)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(12.))
                            .text_color(k.muted)
                            .child(crate::l(locale, "64 · 更低延迟", "64 · Lower latency"))
                            .child(crate::l(locale, "32768 · 更高稳定性", "32768 · Higher stability")),
                    ),
            )
            .child(slider)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .p(px(14.))
                    .rounded(crate::nova::rad(20.))
                    .bg(k.tone)
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(k.ink).whitespace_nowrap().child(crate::l(locale, "请求缓冲大小", "Requested Buffer Size")))
                    .child(div().flex_1().min_w(px(180.)).flex().child(select))
                    .child(
                        Pill::new(k, format!("{}-out-buf-apply", self.id), crate::l(locale, "应用缓冲", "Apply Buffer"))
                            .glyph(Glyph::Check)
                            .look(Look::Solid)
                            .on_click(move |w, cx| {
                                if let Some(cb) = &apply_cb {
                                    cb(req_buf, w, cx);
                                }
                            }),
                    )
                    .child(div().w_full().text_size(px(13.)).text_color(k.muted).child(if req_buf == 0 {
                        crate::l(locale, "由驱动选择缓冲时长", "Buffer duration chosen by driver").to_string()
                    } else if en {
                        format!("Will request {req_buf}-frame hardware buffer")
                    } else {
                        format!("将请求 {req_buf} 帧硬件缓冲")
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(div().pt(px(2.)).child(glyph(Glyph::Spark, 14., k.amber)))
                    .child(caption(
                        k,
                        crate::l(
                            locale,
                            "应用缓冲会重新打开输出设备，播放可能短暂停止；驱动可能采用不同于请求的实际值。",
                            "Applying the buffer reopens the output device and may briefly pause playback; the driver may choose an actual value different from what was requested.",
                        ),
                    )),
            )
    }
}
