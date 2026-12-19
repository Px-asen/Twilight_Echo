use super::*;

impl AudioWorkspaceView {
    pub(super) fn render_equalizer_tab(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let panel_bg = if dark { rgb(0x14161b) } else { rgb(0xffffff) };
        let pill_bg = if dark {
            rgba(0x1f2b3c88)
        } else {
            rgba(0x0f172a0a)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let on_tog_eq = self.actions.on_toggle_eq.clone();
        let on_graphic = self.actions.on_set_eq_mode.clone();
        let on_param = self.actions.on_set_eq_mode.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_ab_a = self.actions.on_switch_audition_branch.clone();
        let on_ab_b = self.actions.on_switch_audition_branch.clone();
        let on_pre_cycle = self.actions.on_apply_eq_preset.clone();
        let on_reset = self.actions.on_apply_eq_preset.clone();
        let on_tog_aud = self.actions.on_toggle_audition.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();
        let on_eq_op = self.actions.on_eq_op.clone();

        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let is_ab_active = model.audition.active;
        let show_preset_menu = model.open_dropdown.as_deref() == Some("eq-preset");

        let next_preset_id = model
            .eq_presets
            .iter()
            .position(|p| p.id == model.active_eq_preset_id)
            .map(|i| (i + 1) % model.eq_presets.len().max(1))
            .and_then(|i| model.eq_presets.get(i))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "flat".into());
        let active_preset_label = model
            .eq_presets
            .iter()
            .find(|p| p.id == model.active_eq_preset_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| crate::l(locale, "选择预设", "Select preset").into());

        // Toolbar (`[图形 | 参数]  ↺ ↻  A B A → B  [选择预设 v] [○ 自动增益补偿] [重置] [另存为]` + right `[已关闭/已开启 switch]`)
        let band_count = || {
                        let count = model.eq_bands.len();
                        let on_10 = self.actions.on_set_eq_band_count.clone();
                        let on_32 = self.actions.on_set_eq_band_count.clone();
                        let audit_10 = format!("{}-eq-10b", self.id);
                        let audit_32 = format!("{}-eq-32b", self.id);
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .child(
                                div()
                                    .on_children_prepainted(move |b, _, cx| crate::audit::record(audit_10.clone(), b, cx))
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-10b",
                                        self.id
                                    ))))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if count <= 10 { rgba(0xffffff16) } else { rgba(0x00000000) })
                                    .text_size(px(11.0))
                                    .text_color(if count <= 10 { ink } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_10 {
                                            cb(10, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "10 段", "10-Band")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |b, _, cx| crate::audit::record(audit_32.clone(), b, cx))
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-32b",
                                        self.id
                                    ))))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if count > 10 { rgba(0xffffff16) } else { rgba(0x00000000) })
                                    .text_size(px(11.0))
                                    .text_color(if count > 10 { ink } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_32 {
                                            cb(32, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "32 段", "32-Band")),
                            )
                    };
        let toolbar = div()
            .w_full()
            .px(px(16.0))
            .py(px(11.0))
            .rounded(px(10.0))
            .bg(panel_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .when(self.embedded_console, |d| d.p_0().pb(px(20.)).mb(px(24.)).rounded_none()
                .bg(gpui::Hsla::transparent_black()).border_0().border_b_1().border_color(border_c))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .when(self.embedded_console, |d| d.w_full().flex_wrap().gap(px(12.)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .when(self.embedded_console, |d| d.hidden())
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-gr",
                                        self.id
                                    ))))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if model.eq_mode == EqMode::Graphic {
                                        rgba(0xffffff16)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(if model.eq_mode == EqMode::Graphic {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if model.eq_mode == EqMode::Graphic {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_graphic {
                                            cb(EqMode::Graphic, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "图形", "Graphic")),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-eq-pm",
                                        self.id
                                    ))))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if model.eq_mode == EqMode::Parametric {
                                        rgba(0xffffff16)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(if model.eq_mode == EqMode::Parametric {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if model.eq_mode == EqMode::Parametric {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_param {
                                            cb(EqMode::Parametric, w, a);
                                        }
                                    })
                                    .child(crate::l(locale, "参数", "Parametric")),
                            ),
                    )
                    .when(!self.embedded_console, |d| d.child(band_count()))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-undo",
                                self.id
                            ))))
                            .px(px(4.0))
                            .text_size(px(13.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            })
                            .child("↺"),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-redo",
                                self.id
                            ))))
                            .px(px(4.0))
                            .text_size(px(13.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_redo {
                                    cb(w, a);
                                }
                            })
                            .child("↻"),
                    )
                    .child({
                        let active_a = !model.audition.active
                            || model.audition.branch == AuditionBranchView::RawA;
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-a",
                                self.id
                            ))))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if active_a { rgba(0x2563eb26) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .font_weight(if active_a { FontWeight::BOLD } else { FontWeight::NORMAL })
                            .text_color(if active_a { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_a {
                                    cb(AuditionBranchView::RawA, w, a);
                                }
                            })
                            .child("A")
                    })
                    .child({
                        let active_b = model.audition.active
                            && model.audition.branch == AuditionBranchView::ProcessedB;
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-ab-b",
                                self.id
                            ))))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if active_b { rgba(0x2563eb26) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .font_weight(if active_b { FontWeight::BOLD } else { FontWeight::NORMAL })
                            .text_color(if active_b { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_b {
                                    cb(AuditionBranchView::ProcessedB, w, a);
                                }
                            })
                            .child("B")
                    })
                    .child({
                        let on_tog_aud = on_tog_aud.clone();
                        let audit_id = format!("{}-eq-ab-tog", self.id);
                        let aud_alias = format!("{}-eq-audition", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(aud_alias.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if is_ab_active { rgba(0x3b82f628) } else { rgba(0x00000000) })
                            .text_size(px(11.5))
                            .text_color(if is_ab_active { rgb(0x60a5fa) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                let next_on = !is_ab_active;
                                if let Some(cb) = &on_tog_aud {
                                    cb(next_on, w, a);
                                }
                            })
                            .child("A → B")
                    })
                    .child({
                        let on_tog_drop = on_tog_drop.clone();
                        let on_pre_cycle = on_pre_cycle.clone();
                        let audit_id = format!("{}-eq-preset", self.id);
                        let id_rec = audit_id.clone();
                        let label = if self.embedded_console || model.active_eq_preset_id.is_empty() {
                            crate::l(locale, "选择预设  ⌄", "Select preset  ⌄").to_string()
                        } else {
                            format!("{active_preset_label}  ⌄")
                        };
                        div().flex().flex_col().child(div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_tog_drop {
                                    cb((!show_preset_menu).then(|| "eq-preset".into()), w, a);
                                } else if let Some(cb) = &on_pre_cycle {
                                    cb(next_preset_id.clone(), w, a);
                                }
                            })
                            .child(label)).when(show_preset_menu, |el|el.child(self.render_eq_catalog(&eq_ui, &eq_ui_snap, panel_bg, border_c, locale)))
                    })
                    .when(self.embedded_console, |d| {
                        let cb=self.actions.on_set_eq_mode.clone();
                        d.child(
                            BohrButton::new(
                                "rhine-eq-advanced",
                                crate::l(locale, "高级设置", "Advanced"),
                            )
                            .size(BohrButtonSize::Sm)
                            .on_click(move|_,w,cx|{ if let Some(cb)=&cb {cb(EqMode::Parametric,w,cx)} }),
                        )
                    })
                    .child({
                        let on_eq_op = on_eq_op.clone();
                        let is_auto = model.eq_auto_preamp;
                        let audit_id = format!("{}-eq-auto-preamp", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(if is_auto { rgba(0x2563eb26) } else { pill_bg })
                            .border_1()
                            .border_color(if is_auto { rgba(0x3b82f688) } else { rgba(0x3b82f630) })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(if is_auto { rgb(0x60a5fa) } else { ink })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                let next = !is_auto;
                                if let Some(cb) = &on_eq_op {
                                    cb(DspEqOp::ToggleAutoPreamp(next), w, a);
                                }
                            })
                            .child(if is_auto {
                                crate::l(locale, "●  自动增益补偿", "●  Auto Preamp")
                            } else {
                                crate::l(locale, "○  自动增益补偿", "○  Auto Preamp")
                            })
                    })
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-eq-reset",
                                self.id
                            ))))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_reset {
                                    cb("flat".to_string(), w, a);
                                }
                            })
                            .child(crate::l(locale, "重置", "Reset")),
                    )
                    .child({
                        let eq_save = eq_ui.clone();
                        let saving = eq_ui_snap.saving_preset;
                        let audit_id = format!("{}-eq-save-as", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(if saving { rgba(0x2563eb26) } else { pill_bg })
                            .border_1()
                            .border_color(rgba(0x3b82f630))
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                eq_save.update(a, |st, cx| {
                                    st.saving_preset = !st.saving_preset;
                                    if st.saving_preset && st.preset_draft_name.is_empty() {
                                        st.preset_draft_name.clear();
                                    }
                                    cx.notify();
                                });
                            })
                            .child(crate::l(locale, "另存为", "Save as"))
                    }),
            )
            .child(
                div()
                    .px(px(10.0))
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .bg(rgba(0xffffff07))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.embedded_console, |d| d.hidden())
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(if model.eq_enabled { ink } else { muted })
                            .child(if model.eq_enabled {
                                crate::l(locale, "已开启", "On")
                            } else {
                                crate::l(locale, "已关闭", "Off")
                            }),
                    )
                    .child(
                        BohrSwitch::new(format!("{}-eq-en", self.id), model.eq_enabled)
                            .size(BohrSwitchSize::Md)
                            .subtle_off(true)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_tog_eq {
                                    cb(v, w, a);
                                }
                            }),
                    ),
            );

        if model.eq_mode == EqMode::Parametric {
            return self.render_parametric_eq_tab(window, cx, pal);
        }

        // EqualizerPage's graph surface follows html[data-theme], while its
        // response color inherits the terminal accent. The two tones can differ.
        let mut graph_palette = *pal;
        if self.embedded_console && let Some(confirmed) = crate::ActiveThemeState::try_global(cx) {
            graph_palette.is_dark = confirmed.palette.is_dark;
            graph_palette.card_bg = confirmed.palette.card_bg;
            graph_palette.card_border = confirmed.palette.card_border;
        }
        let curve_card = self.render_eq_curve_canvas(window, cx, &graph_palette);
        let bottom_panel = self.render_graphic_fader_bank(&eq_ui, &graph_palette, window, cx);

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .when(self.embedded_console, |d| d.px_0().gap(px(30.)).text_color(pal.fg))
            .when(self.embedded_console, |d| d.child(self.console_graphic_header(pal, locale)))
            .child(self.render_opra_browser(pal, locale, window, cx))
            .child(toolbar)
            .when(eq_ui_snap.saving_preset, |this| {
                let eq_in = eq_ui.clone();
                let eq_btn = eq_ui.clone();
                let eq_cancel = eq_ui.clone();
                let on_save_cb = self.actions.on_eq_op.clone();
                this.child(
                    div()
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
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .child(
                                    BohrInput::new(
                                        format!("{}-eq-save-input", self.id),
                                        eq_ui_snap.preset_draft_name.clone(),
                                    )
                                    .placeholder(crate::l(locale, "输入预设名称", "Enter preset name"))
                                    .on_change(move |v, _, a| {
                                        eq_in.update(a, |st, cx| {
                                            st.preset_draft_name = v;
                                            cx.notify();
                                        });
                                    }),
                                ),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-eq-save-confirm", self.id),
                                crate::l(locale, "保存预设", "Save preset"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_, w, a| {
                                    let name = eq_btn.read(a).preset_draft_name.trim().to_string();
                                    if let Some(cb) = &on_save_cb
                                    {
                                        cb(DspEqOp::SavePreset(name), w, a);
                                    }
                                    eq_btn.update(a, |st, cx| {
                                        st.saving_preset = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-eq-save-cancel", self.id),
                                crate::l(locale, "取消", "Cancel"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Ghost)
                                .on_click(move |_, _, a| {
                                    eq_cancel.update(a, |st, cx| {
                                        st.saving_preset = false;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
            })
            .child(
                div()
                    .w_full()
                    .p(px(18.0))
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .when(self.embedded_console, |d| d.bg(graph_palette.card_bg)
                        .border_color(graph_palette.card_border).rounded(px(16.)))
                    .child(curve_card)
                    .when(self.embedded_console, |d| d.child(band_count()))
                    .child(bottom_panel),
            );
        if self.embedded_console { self.console_graphic_frame(body,window,cx,pal) } else { body }
    }
}
