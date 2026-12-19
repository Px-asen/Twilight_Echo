use super::*;

impl AudioWorkspaceView {
    /// `输出` tab matching Electron `46_dsp_output.png`:
    /// Save bar + Left `场景输出设置` card (Headroom / 升频策略 / 输出采样率 / 重采样质量 / 安全限幅)
    /// + Right `设备缓冲` card (实际缓冲 / 输出延迟 / 设备采样率 / slider / 请求缓冲大小 / 应用缓冲).
    pub(super) fn render_output_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
        let model = &self.model;
        let out = &model.output_stage;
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

        let current_scene_name = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default".to_string());

        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_revert = self.actions.on_revert.clone();
        let on_apply = self.actions.on_apply.clone();

        let save_bar = div()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(9.0))
            .bg(panel_bg)
            .border_1()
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
                    .child(div().size(px(6.0)).rounded_full().bg(if model.dirty {
                        rgb(0xf59e0b)
                    } else {
                        rgb(0x22c55e)
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(if model.dirty {
                                rgb(0xfbbf24)
                            } else {
                                rgb(0x86efac)
                            })
                            .child(if model.dirty {
                                crate::l(locale, "未保存更改", "Unsaved changes")
                            } else {
                                crate::l(locale, "已保存", "Saved")
                            }),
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
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(locale, "场景", "Scene")),
                    )
                    .child(
                        div()
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(current_scene_name.clone()),
                    )
                    .child(
                        BohrButton::new(format!("{}-out-undo", self.id), "↺")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(!model.can_undo)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(format!("{}-out-redo", self.id), "↻")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(!model.can_redo)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_redo {
                                    cb(w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-out-revert", self.id),
                            crate::l(locale, "还原", "Revert"),
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_revert {
                                cb(w, a);
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-out-apply", self.id),
                            crate::l(locale, "保存更改", "Save changes"),
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(if model.dirty {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_apply {
                                cb(w, a);
                            }
                        }),
                    ),
            );

        let emit_out = |next: DspOutputStageModel,
                        cb: &Option<Rc<dyn Fn(DspOutputStageModel, &mut Window, &mut App)>>,
                        w: &mut Window,
                        a: &mut App| {
            if let Some(cb) = cb {
                cb(next, w, a);
            }
        };

        let left_card = div()
            .flex_1()
            .min_w_0()
            .p(px(20.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(18.0))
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
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "场景输出设置", "Scene Output Settings")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!("Belongs to scene \"{current_scene_name}\"; applied after saving changes.")
                                    } else {
                                        format!("属于场景「{current_scene_name}」，保存更改后应用。")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(if model.dirty {
                                crate::l(locale, "•  待保存", "•  Pending")
                            } else {
                                crate::l(locale, "•  已应用", "•  Applied")
                            }),
                    ),
            )
            // Headroom row
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::l(locale, "Headroom 数字余量管理", "Digital Headroom")),
                    )
                    .child(div().text_size(px(11.5)).text_color(muted).child(
                        crate::l(
                            locale,
                            "在 DSP 与重采样前预留衰减余量（推荐 -3.0 dB），消除插值过冲削波 (ISP)。",
                            "Reserve attenuation headroom before DSP and resampling (-3.0 dB recommended) to prevent inter-sample peak (ISP) clipping.",
                        ),
                    ))
                    .child(
                        BohrSwitch::new(
                            format!("{}-out-headroom", self.id),
                            out.headroom_enabled,
                        )
                        .size(BohrSwitchSize::Md)
                        .subtle_off(true)
                        .on_toggle({
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            move |v, w, a| {
                                let mut next = base.clone();
                                next.headroom_enabled = v;
                                emit_out(next, &cb, w, a);
                            }
                        }),
                    )
                    .when(out.headroom_enabled, |el| {
                        let base = out.clone();
                        let cb = self.actions.on_update_output_stage.clone();
                        el.child(labeled_slider_row(
                            format!("{}-out-hr-db", self.id),
                            crate::l(locale, "余量衰减幅度", "Headroom attenuation"),
                            "dB",
                            out.headroom_gain_db,
                            -12.0,
                            0.0,
                            0.5,
                            false,
                            move |v, w, a| {
                                let mut next = base.clone();
                                next.headroom_gain_db = v;
                                emit_out(next, &cb, w, a);
                            },
                            pal,
                        ))
                    }),
            )
            // 升频策略模式
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "升频策略模式", "Upsampling Mode")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "跟随设备，或选择固定频率、最高 PCM 与整数倍升频。",
                                        "Follow device, or pick a fixed rate, max PCM, or integer multiple.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0));
                        for mode in DspOutputTargetRateMode::ALL {
                            let active = out.target_rate_mode == *mode;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            let m_copy = *mode;
                            bar = bar.child(
                                BohrButton::new(
                                    format!("{}-out-mode-{}", self.id, mode.as_str()),
                                    mode.localized_label(locale),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(active)
                                .on_click(move |_, w, a| {
                                    let mut next = base.clone();
                                    next.target_rate_mode = m_copy;
                                    emit_out(next, &cb, w, a);
                                }),
                            );
                        }
                        bar
                    }),
            )
            // 输出采样率
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "输出采样率", "Output Sample Rate")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "默认跟随设备；固定后由 DSP 重采样到目标采样率。",
                                        "Follows device by default; when fixed, DSP resamples to the target rate.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                BohrButton::new(
                                    format!("{}-out-sr-dev", self.id),
                                    crate::l(locale, "跟随设备", "Follow device"),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(out.target_rate_mode == DspOutputTargetRateMode::Device)
                                .on_click({
                                    let base = out.clone();
                                    let cb = self.actions.on_update_output_stage.clone();
                                    move |_, w, a| {
                                        let mut next = base.clone();
                                        next.target_rate_mode = DspOutputTargetRateMode::Device;
                                        emit_out(next, &cb, w, a);
                                    }
                                }),
                            );
                        for (hz, lbl) in [
                            (44_100_u32, "44.1 kHz"),
                            (48_000, "48 kHz"),
                            (88_200, "88.2 kHz"),
                            (96_000, "96 kHz"),
                            (176_400, "176.4 kHz"),
                            (192_000, "192 kHz"),
                        ] {
                            let active = out.target_rate_mode == DspOutputTargetRateMode::Fixed
                                && out.fixed_sample_rate_hz == hz;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            bar = bar.child(
                                BohrButton::new(format!("{}-out-sr-{hz}", self.id), lbl)
                                    .size(BohrButtonSize::Sm)
                                    .active(active)
                                    .on_click(move |_, w, a| {
                                        let mut next = base.clone();
                                        next.target_rate_mode = DspOutputTargetRateMode::Fixed;
                                        next.fixed_sample_rate_hz = hz;
                                        emit_out(next, &cb, w, a);
                                    }),
                            );
                        }
                        bar
                    }),
            )
            // 重采样质量
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "重采样质量", "Resampler Quality")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "仅在采样率改变时生效；更高质量需要更多计算资源。",
                                        "Applied only when sample rate changes; higher quality uses more CPU.",
                                    )),
                            ),
                    )
                    .child({
                        let mut bar = div()
                            .p(px(3.0))
                            .rounded(px(9.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0));
                        for q in DspResamplerQuality::ALL {
                            let active = out.resampler_quality == *q;
                            let base = out.clone();
                            let cb = self.actions.on_update_output_stage.clone();
                            let q_copy = *q;
                            bar = bar.child(
                                BohrButton::new(
                                    format!("{}-out-qual-{}", self.id, q.as_str()),
                                    q.localized_label(locale),
                                )
                                .size(BohrButtonSize::Sm)
                                .active(active)
                                .on_click(move |_, w, a| {
                                    let mut next = base.clone();
                                    next.resampler_quality = q_copy;
                                    emit_out(next, &cb, w, a);
                                }),
                            );
                        }
                        bar
                    }),
            )
            // 相位与抖动
            .child(labeled_select_row(
                format!("{}-out-phase", self.id),
                crate::l(locale, "滤波器相位响应", "Filter Phase Response"),
                crate::l(locale, "线性相位、中间相位或最小相位滤波特征", "Linear, intermediate, or minimum-phase filter characteristic"),
                out.resampler_phase.as_str(),
                DspResamplerPhase::ALL
                    .iter()
                    .map(|p| SelectOption::new(p.as_str(), p.localized_label(locale)))
                    .collect(),
                model.open_dropdown.as_deref() == Some("out-phase"),
                false,
                {
                    let on_tog = self.actions.on_toggle_dropdown.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "out-phase".into()), w, a);
                        }
                    }
                },
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        if let Some(phase) = DspResamplerPhase::ALL.iter().copied().find(|p| p.as_str() == v.as_ref()) {
                            let mut next = base.clone();
                            next.resampler_phase = phase;
                            emit_out(next, &cb, w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-out-dither", self.id),
                crate::l(locale, "量化抖动 (Dither)", "Dither"),
                crate::l(locale, "降低 16-bit/24-bit 截断产生的量化失真", "Reduce quantization distortion when truncating to 16-bit/24-bit"),
                out.dither.as_str(),
                DspDitherMode::ALL
                    .iter()
                    .map(|d| SelectOption::new(d.as_str(), d.localized_label(locale)))
                    .collect(),
                model.open_dropdown.as_deref() == Some("out-dither"),
                false,
                {
                    let on_tog = self.actions.on_toggle_dropdown.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "out-dither".into()), w, a);
                        }
                    }
                },
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        if let Some(dither) = DspDitherMode::ALL.iter().copied().find(|d| d.as_str() == v.as_ref()) {
                            let mut next = base.clone();
                            next.dither = dither;
                            emit_out(next, &cb, w, a);
                        }
                    }
                },
                pal,
            ))
            // 安全限幅
            .child(labeled_switch_row(
                format!("{}-out-clamp", self.id),
                crate::l(locale, "安全限幅 (Safety Clamp)", "Safety Clamp"),
                crate::l(locale, "将 PCM 输出限制在数字满幅范围内，防止削波。", "Clamp PCM output to digital full scale to prevent clipping."),
                out.safety_clamp,
                false,
                {
                    let base = out.clone();
                    let cb = self.actions.on_update_output_stage.clone();
                    move |v, w, a| {
                        let mut next = base.clone();
                        next.safety_clamp = v;
                        emit_out(next, &cb, w, a);
                    }
                },
                pal,
            ));

        let req_buf = if model.requested_buffer_frames > 0 {
            model.requested_buffer_frames
        } else {
            out.requested_buffer_frames
        };
        let slider_val = if req_buf == 0 {
            1024.0
        } else {
            (req_buf as f64).clamp(64.0, 32768.0)
        };
        let on_buf_draft = self.actions.on_set_buffer_draft.clone();
        let on_buf_apply = self.actions.on_apply_buffer.clone();
        let on_tog_buf = self.actions.on_toggle_dropdown.clone();

        let right_card = div()
            .w(px(350.0))
            .flex_shrink_0()
            .p(px(20.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(18.0))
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
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "设备缓冲", "Device Buffer")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "在响应速度与播放稳定性之间取得平衡。",
                                        "Balance responsiveness and playback stability.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x4ade80))
                            .child(crate::l(locale, "•  设备 · 立即应用", "•  Device · Immediate")),
                    ),
            )
            .child(
                div()
                    .pb(px(16.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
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
                                    .child(crate::l(locale, "实际缓冲", "Actual Buffer")),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.actual_buffer_frames
                                            .filter(|v| *v > 0)
                                            .map(|v| {
                                                if locale.is_en() {
                                                    format!("{v} frames")
                                                } else {
                                                    format!("{v} 帧")
                                                }
                                            })
                                            .unwrap_or_else(|| {
                                                crate::l(locale, "—  未报告", "—  Unreported").into()
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(locale, "输出延迟", "Output Latency")),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.output_latency_ms
                                            .filter(|v| *v > 0.0)
                                            .map(|v| format!("{v:.1} ms"))
                                            .unwrap_or_else(|| "—  ms".into()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(locale, "设备采样率", "Device Rate")),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(
                                        out.actual_sample_rate_hz
                                            .filter(|r| *r > 0)
                                            .map(|r| format!("{:.1} kHz", r as f64 / 1000.0))
                                            .unwrap_or_else(|| "— kHz".into()),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(labeled_slider_row(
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
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    cb(v.round() as u32, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(crate::l(locale, "64 · 更低延迟", "64 · Lower latency"))
                            .child(crate::l(locale, "32768 · 更高稳定性", "32768 · Higher stability")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(locale, "请求缓冲大小", "Requested Buffer Size")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrSelect::new(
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
                                .open(model.open_dropdown.as_deref() == Some("out-buf"))
                                .on_toggle(move |open, w, a| {
                                    if let Some(cb) = &on_tog_buf {
                                        cb(open.then(|| "out-buf".into()), w, a);
                                    }
                                })
                                .on_select(move |val, w, a| {
                                    if let Some(cb) = &on_buf_draft
                                        && let Ok(n) = val.parse::<u32>()
                                    {
                                        cb(n, w, a);
                                    }
                                }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-out-buf-apply", self.id),
                                    crate::l(locale, "✓  应用缓冲", "✓  Apply Buffer"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_buf_apply {
                                        cb(req_buf, w, a);
                                    }
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(if req_buf == 0 {
                                crate::l(locale, "由驱动选择缓冲时长", "Buffer duration chosen by driver").to_string()
                            } else if locale.is_en() {
                                format!("Will request {req_buf}-frame hardware buffer")
                            } else {
                                format!("将请求 {req_buf} 帧硬件缓冲")
                            }),
                    ),
            )
            .child(
                div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(border_c)
                    .text_size(px(11.0))
                    .line_height(px(18.0))
                    .text_color(muted)
                    .child(crate::l(
                        locale,
                        "ⓘ  应用缓冲会重新打开输出设备，播放可能短暂停止；驱动可能采用不同于请求的实际值。",
                        "ⓘ  Applying the buffer reopens the output device and may briefly pause playback; the driver may choose an actual value different from what was requested.",
                    )),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(save_bar)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(12.0))
                    .child(left_card)
                    .child(right_card),
            )
    }
}
