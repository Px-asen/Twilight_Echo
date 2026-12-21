use super::*;

impl AudioWorkspaceView {
    pub(super) fn render_header(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
        let model = &self.model;
        let tab = model.active_tab;
        let on_tab_ov = self.actions.on_select_tab.clone();
        let on_tab_eq = self.actions.on_select_tab.clone();
        let on_tab_rack = self.actions.on_select_tab.clone();
        let on_tab_out = self.actions.on_select_tab.clone();
        let on_tab_lib = self.actions.on_select_tab.clone();
        let on_toggle_dsp = self.actions.on_toggle_dsp.clone();

        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a12)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let pill_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a07)
        };

        let nav_tab = |id: String,
                       label: &'static str,
                       active: bool,
                       has_dot: bool,
                       on_click: Option<Rc<dyn Fn(&mut Window, &mut App)>>| {
            let audit = id.clone();
            let mut el = div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                .id(ElementId::Name(SharedString::from(id)))
                .h(px(46.0))
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { ink } else { rgba(0x00000000) })
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { ink } else { muted })
                .child(label);
            if has_dot {
                el = el.child(div().size(px(4.5)).rounded_full().bg(if model.eq_enabled {
                    rgb(0x3b82f6)
                } else {
                    muted.opacity(0.6)
                }));
            }
            if let Some(cb) = on_click {
                el = el.on_mouse_down(MouseButton::Left, move |_, w, a| cb(w, a));
            }
            el
        };

        let on_ov_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_ov.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Overview, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_eq_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_eq.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Equalizer, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_rack_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_rack.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::DspRack, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_out_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_out.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Output, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });
        let on_lib_cb: Option<Rc<dyn Fn(&mut Window, &mut App)>> = on_tab_lib.map(|cb| {
            Rc::new(move |w: &mut Window, a: &mut App| cb(AudioWorkspaceTab::Library, w, a))
                as Rc<dyn Fn(&mut Window, &mut App)>
        });

        let sample = |rate: u32| format!("{} kHz", rate as f64 / 1000.);
        let rate_khz = model
            .output_stage
            .actual_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(sample)
            .unwrap_or_else(|| "—".into());
        let src_khz = model
            .output_stage
            .source_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(sample)
            .unwrap_or_else(|| crate::l(locale, "无输入", "No input").into());
        let mode_text = if model.dirty {
            crate::l(locale, "有未保存更改", "Unsaved changes")
        } else if model.ack_revision.is_none() {
            crate::l(locale, "等待音频引擎", "Waiting for audio engine")
        } else if model.direct_mode || !model.dsp_enabled {
            crate::l(locale, "Direct 直通", "Direct")
        } else {
            crate::l(locale, "DSP 已激活", "DSP Active")
        };

        div()
            .flex()
            .flex_col()
            .w_full()
            // Sub-nav bar (`总览 | 均衡器 • | 效果链 | 输出 | 资料库` + `[DSP] [信号路径] [弹出窗口]`)
            .child(
                div()
                    .w_full()
                    .h(px(46.0))
                    .px(px(28.0))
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
                            .gap(px(24.0))
                            .child(nav_tab(
                                format!("{}-tab-ov", self.id),
                                crate::l(locale, "总览", "Overview"),
                                tab == AudioWorkspaceTab::Overview,
                                false,
                                on_ov_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-eq", self.id),
                                crate::l(locale, "均衡器", "Equalizer"),
                                tab == AudioWorkspaceTab::Equalizer,
                                true,
                                on_eq_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-rack", self.id),
                                crate::l(locale, "效果链", "DSP Rack"),
                                tab == AudioWorkspaceTab::DspRack,
                                false,
                                on_rack_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-out", self.id),
                                crate::l(locale, "输出", "Output"),
                                tab == AudioWorkspaceTab::Output,
                                false,
                                on_out_cb,
                            ))
                            .child(nav_tab(
                                format!("{}-tab-lib", self.id),
                                crate::l(locale, "资料库", "Library"),
                                tab == AudioWorkspaceTab::Library,
                                false,
                                on_lib_cb,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(10.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .child(
                                        BohrSwitch::new(
                                            format!("{}-master-dsp", self.id),
                                            model.dsp_enabled,
                                        )
                                        .size(BohrSwitchSize::Md)
                                        .subtle_off(true)
                                        .on_toggle(
                                            move |v, w, a| {
                                                if let Some(cb) = &on_toggle_dsp {
                                                    cb(v, w, a);
                                                }
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted)
                                            .child("DSP"),
                                    ),
                            )
                            .child({
                                let open_sig = model.open_dropdown.as_deref() == Some("signal-path");
                                let on_sig = self.actions.on_toggle_dropdown.clone();
                                let sig_id = format!("{}-sigpath-btn", self.id);
                                let sig_audit = sig_id.clone();
                                div()
                                    .on_children_prepainted(move |b, _, cx| {
                                        crate::audit::record(sig_audit.clone(), b, cx);
                                    })
                                    .id(ElementId::Name(SharedString::from(sig_id)))
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(if open_sig { rgba(0x3b82f624) } else { pill_bg })
                                    .border_1()
                                    .border_color(if open_sig { rgb(0x3b82f6) } else { border_c })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(if open_sig { ink } else { muted })
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_sig {
                                            cb((!open_sig).then(|| "signal-path".into()), w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "☍  信号路径", "☍  Signal Path"))
                            })
                            .child({
                                let (_, det_label) =
                                    Self::detached_view_layout_for(model, self.detached_host, locale);
                                let on_pop = if self.detached_host {
                                    self.actions
                                        .on_dock_detached
                                        .clone()
                                        .or_else(|| self.actions.on_open_detached.clone())
                                } else {
                                    self.actions.on_open_detached.clone()
                                };
                                let det_id = format!("{}-detach-btn", self.id);
                                let det_audit = det_id.clone();
                                let pop_audit = format!("{}-popout-btn", self.id);
                                div()
                                    .on_children_prepainted(move |b, _, cx| {
                                        crate::audit::record(det_audit.clone(), b.clone(), cx);
                                        crate::audit::record(pop_audit.clone(), b, cx);
                                    })
                                    .id(ElementId::Name(SharedString::from(det_id)))
                                    .px(px(11.0))
                                    .h(px(28.0))
                                    .rounded(px(7.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_pop {
                                            cb(w, a);
                                        }
                                    })
                                    .child(det_label)
                            }),
                    ),
            )
            // Telemetry bar (`● Direct 直通 | PCM_U8 ... > Direct 直通 > 🎧 ... | ACK 4 / 4`)
            .child(
                div()
                    .w_full()
                    .h(px(34.0))
                    .px(px(28.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().size(px(5.5)).rounded_full().bg(
                                        if model.dsp_enabled && !model.direct_mode {
                                            rgb(0x22c55e)
                                        } else {
                                            muted.opacity(0.65)
                                        },
                                    ))
                                    .child(mode_text),
                            )
                            .child(div().text_color(muted.opacity(0.35)).child("|"))
                            .child(src_khz.clone())
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(mode_text)
                            .child(div().text_color(muted.opacity(0.45)).child("›"))
                            .child(if locale.is_en() {
                                format!("Output  {rate_khz}")
                            } else {
                                format!("输出  {rate_khz}")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted.opacity(0.75))
                            .child(
                                model
                                    .ack_revision
                                    .map(|rev| format!("ACK  {rev}"))
                                    .unwrap_or_default(),
                            ),
                    ),
            )
            // Notice banner when Direct mode or DSP bypassed (shown on Equalizer / DspRack / Output like Electron)
            .when(
                matches!(
                    tab,
                    AudioWorkspaceTab::Equalizer
                        | AudioWorkspaceTab::DspRack
                        | AudioWorkspaceTab::Output
                ),
                |this| {
                    this.child(
                        div().w_full().px(px(28.0)).pt(px(12.0)).child(
                            div()
                                .w_full()
                                .px(px(14.0))
                                .py(px(10.0))
                                .rounded(px(8.0))
                                .bg(if dark {
                                    rgba(0xffffff05)
                                } else {
                                    rgba(0x0f172a05)
                                })
                                .border_1()
                                .border_color(border_c)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(
                                    (if !model.status_message.is_empty() {
                                        model.status_message.as_str()
                                    } else if model.dirty {
                                        crate::l(
                                            locale,
                                            "草稿尚未应用，请在机架中保存或还原。",
                                            "Draft changes not yet applied. Save or revert in the rack.",
                                        )
                                    } else if model.direct_mode || !model.dsp_enabled {
                                        crate::l(
                                            locale,
                                            "ⓘ  Direct 正在旁路音效，退出直通后才能听到调整。",
                                            "ⓘ  Direct mode is bypassing effects; disable Direct to hear adjustments.",
                                        )
                                    } else {
                                        crate::l(locale, "ⓘ  DSP 已启用。", "ⓘ  DSP enabled.")
                                    })
                                    .to_owned(),
                                ),
                        ),
                    )
                },
            )
            .when(model.open_dropdown.as_deref() == Some("signal-path"), |this| {
                let active_nodes = model
                    .nodes
                    .iter()
                    .filter(|n| n.enabled && !model.direct_mode && model.dsp_enabled)
                    .map(|n| n.kind.localized_label(locale))
                    .collect::<Vec<_>>()
                    .join(" → ");
                let stages = if active_nodes.is_empty() {
                    crate::l(
                        locale,
                        "Direct 直通（无活跃 DSP 节点）",
                        "Direct (no active DSP nodes)",
                    )
                    .to_string()
                } else {
                    active_nodes
                };
                let headroom_txt = if model.output_stage.headroom_enabled {
                    if locale.is_en() {
                        format!("Headroom {:.1} dB", model.output_stage.headroom_gain_db)
                    } else {
                        format!("余量 {:.1} dB", model.output_stage.headroom_gain_db)
                    }
                } else {
                    crate::l(locale, "余量关闭", "Headroom off").into()
                };
                this.child(
                    div().w_full().px(px(28.0)).pt(px(8.0)).child(
                        div()
                            .w_full()
                            .px(px(14.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "实时信号路径", "Live Signal Path")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Source ({src_khz}) → {stages} → OutputStage ({}, {}, {}) → Output ({rate_khz})",
                                            model.output_stage.target_rate_mode.localized_label(locale),
                                            model.output_stage.resampler_quality.localized_label(locale),
                                            headroom_txt,
                                        )
                                    } else {
                                        format!(
                                            "源 ({src_khz}) → {stages} → OutputStage ({}, {}, {}) → 输出 ({rate_khz})",
                                            model.output_stage.target_rate_mode.label(),
                                            model.output_stage.resampler_quality.label(),
                                            headroom_txt,
                                        )
                                    }),
                            ),
                    ),
                )
            })
    }
}
