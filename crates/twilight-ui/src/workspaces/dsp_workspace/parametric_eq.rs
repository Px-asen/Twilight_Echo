use super::*;

impl AudioWorkspaceView {
    /// Studio Parametric EQ layout matching Electron `45_eq_parametric.png`:
    /// top bar (`↺ ↻ [A] B A→B [图形 | 参数]`, centered `[选择预设 ⌄]`, right `[⏻ 已旁路] ⋯`),
    /// log-frequency interactive canvas with numbered colored nodes + right `BAND 01` rotary dial inspector
    /// + analyzer strip + `手动 EQ 频段` table.
    pub(super) fn render_parametric_eq_tab(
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
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let grid_c = pal.card_border;

        let on_graphic = self.actions.on_set_eq_mode.clone();
        let on_param = self.actions.on_set_eq_mode.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_tog_eq = self.actions.on_toggle_eq.clone();
        let on_upd_band = self.actions.on_update_eq_band.clone();
        let on_sel_band = self.actions.on_select_eq_band.clone();
        let on_preamp = self.actions.on_set_eq_preamp.clone();
        let on_pre_cycle = self.actions.on_apply_eq_preset.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();
        let on_tog_aud = self.actions.on_toggle_audition.clone();
        let on_ab_branch = self.actions.on_switch_audition_branch.clone();
        let on_eq_op = self.actions.on_eq_op.clone();
        let on_ov_op = self.actions.on_overview_op.clone();
        let eq_next = !model.eq_enabled;

        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let range_db = if eq_ui_snap.display_range_db >= 20.0 { 24.0 } else { 12.0 };
        let parameter_editor = window.use_keyed_state(format!("{}-parameter-editor", self.id), cx, |w, cx| {
            eq_parameter_edit::Editor::new(&self.model.eq_bands, self.model.selected_band_idx, w, cx)
        });
        parameter_editor.update(cx, |s, cx| s.sync(&self.model.eq_bands, self.model.selected_band_idx, on_eq_op.clone(), on_sel_band.clone(), range_db, window, cx));
        let mut shown_model = self.model.clone();
        if let Some(bands) = &parameter_editor.read(cx).preview { shown_model.eq_bands = bands.clone(); }
        let model = &shown_model;
        let selected_bands = parameter_editor.read(cx).selected.clone();
        let show_inspector = parameter_editor.read(cx).inspector_visible();
        let edit = parameter_editor.clone();
        let on_upd_band: Option<Rc<dyn Fn(usize, EqBandModel, &mut Window, &mut App)>> = Some(Rc::new(move |i, next, w, cx| {
            edit.update(cx, |s, cx| {
                if let Some(old) = s.bands.get(i) { let patch = eq_parameter_edit::Patch::difference(old, &next); s.edit(i, patch, w, cx); }
            });
        }));
        let edit = parameter_editor.clone(); let operation = on_eq_op.clone();
        let on_eq_op: Option<Rc<dyn Fn(DspEqOp, &mut Window, &mut App)>> = Some(Rc::new(move |op, w, cx| {
            if let DspEqOp::RemoveBand(i) = op { edit.update(cx, |s, cx| s.remove(i, w, cx)); }
            else { edit.update(cx, |s, cx| s.finish(w, cx)); if let Some(cb) = &operation { cb(op, w, cx); } }
        }));
        let has_fr = model.headphone_fr.is_some();
        let effective_view = if has_fr {
            model.eq_response_view
        } else {
            EqResponseView::Dsp
        };
        let is_hp_view = effective_view == EqResponseView::Headphone;

        let spectrum_state = window.use_keyed_state(format!("{}-peq-spectrum", self.id), cx, |_, _| eq_spectrum::Spectrum::default());
        let spectrum_frame = eq_spectrum::frame(&spectrum_state, &format!("{}-peq", self.id), model, !is_hp_view && model.overview.fft_enabled, window, cx);
        let spectrum_range = spectrum_frame.range;
        let sr_hz = model
            .output_stage
            .actual_sample_rate_hz
            .map(|r| r as f64)
            .unwrap_or(model.eq_sample_rate_hz);
        let show_peq_preset = model.open_dropdown.as_deref() == Some("peq-preset");
        let show_peq_more = model.open_dropdown.as_deref() == Some("peq-more");
        let active_preset_label = model
            .eq_presets
            .iter()
            .find(|p| p.id == model.active_eq_preset_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| crate::l(locale, "选择预设", "Select preset").into());
        let next_preset_id = model
            .eq_presets
            .iter()
            .position(|p| p.id == model.active_eq_preset_id)
            .map(|i| (i + 1) % model.eq_presets.len().max(1))
            .and_then(|i| model.eq_presets.get(i))
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "flat".into());

        let band_colors: [(u8, u8, u8); 10] = [
            (96, 165, 250),
            (56, 189, 248),
            (52, 211, 153),
            (217, 179, 108),
            (226, 149, 120),
            (216, 160, 200),
            (165, 180, 252),
            (244, 154, 154),
            (125, 195, 232),
            (116, 185, 205),
        ];

        let sel_idx = parameter_editor.read(cx).primary.unwrap_or(0);
        let sel_band = parameter_editor.read(cx).primary.and_then(|i| model.eq_bands.get(i)).cloned();
        let sel_freq = sel_band.as_ref().map(|b| b.frequency).unwrap_or(31.0);
        let sel_gain = sel_band.as_ref().map(|b| b.gain).unwrap_or(0.0);
        let sel_q = sel_band.as_ref().map(|b| b.q).unwrap_or(1.0);
        let sel_enabled = sel_band.as_ref().map(|b| b.enabled).unwrap_or(true);
        let sel_filter_type = sel_band.as_ref().map(|b| b.filter_type).unwrap_or(EqFilterType::Peak);
        let sel_filter = sel_filter_type.localized_label(locale);

        let bands_copy = model.eq_bands.clone();
        let individual_curves: Vec<_> = model.eq_bands.iter()
            .map(|band| {
                let mut shown = band.clone();
                shown.enabled = true;
                compute_band_response(&shown, model.eq_mode, model.eq_sample_rate_hz, EQ_DEFAULT_POINT_COUNT)
            })
            .collect();
        let curve = compute_composite_response(
            &model.eq_bands,
            model.eq_preamp_db,
            model.eq_mode,
            model.eq_sample_rate_hz,
            EQ_DEFAULT_POINT_COUNT,
        );
        let (hp_comparison, hp_band_curves): (
            Option<FrequencyResponseComparison>,
            Vec<Vec<EqResponsePoint>>,
        ) = if is_hp_view {
            if let Some(fr) = &model.headphone_fr {
                let acoustic_filter = compute_composite_response(
                    &model.eq_bands,
                    0.0,
                    model.eq_mode,
                    model.eq_sample_rate_hz,
                    EQ_DEFAULT_POINT_COUNT,
                );
                let freqs = sample_log_frequencies(
                    EQ_DEFAULT_POINT_COUNT,
                    EQ_MIN_FREQ_HZ,
                    EQ_MAX_FREQ_HZ,
                );
                let comparison =
                    compute_frequency_response_comparison(fr, &acoustic_filter, &freqs);
                let band_curves = if eq_ui_snap.show_individual_filters {
                    model
                        .eq_bands
                        .iter()
                        .filter(|b| is_eq_band_active(b, model.eq_mode))
                        .map(|b| compute_band_response(b, model.eq_mode, model.eq_sample_rate_hz, 97))
                        .collect()
                } else {
                    Vec::new()
                };
                (Some(comparison), band_curves)
            } else {
                (None, Vec::new())
            }
        } else {
            (None, Vec::new())
        };

        let circle_pts = |cx_f: f32, cy_f: f32, r: f32| -> Vec<Point<Pixels>> {
            (0..24)
                .map(|i| {
                    let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                    point(px(cx_f + r * a.cos()), px(cy_f + r * a.sin()))
                })
                .collect()
        };

        let ui_layers = eq_ui_snap.clone();
        let selected_on_curve = selected_bands.clone();
        let plot_canvas = div()
            .relative()
            .size_full()
            .when(!is_hp_view, |this| this.cursor_pointer())
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        let w = f32::from(bounds.size.width).max(1.0);
                        let h = f32::from(bounds.size.height).max(1.0);
                        let step = range_db / 3.0;
                        let grid_vals = [-range_db, -2.0 * step, -step, 0.0, step, 2.0 * step, range_db];
                        for db in grid_vals {
                            let y = bounds.origin.y
                                + px(h * (1.0 - gain_to_unit_ratio(db, -range_db, range_db) as f32));
                            let mut pb = PathBuilder::stroke(px(if db == 0.0 { 1.1 } else { 0.7 }));
                            pb.move_to(point(bounds.origin.x, y));
                            pb.line_to(point(bounds.origin.x + px(w), y));
                            if let Ok(path) = pb.build() {
                                win.paint_path(
                                    path,
                                    if db == 0.0 {
                                        hsla_from_rgb_u8(120, 146, 178, 0.55)
                                    } else {
                                        grid_c.opacity(0.35)
                                    },
                                );
                            }
                        }
                        for freq in [
                            50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
                        ] {
                            let x = bounds.origin.x + px(w * freq_to_log_ratio(freq) as f32);
                            let mut pb = PathBuilder::stroke(px(0.7));
                            pb.move_to(point(x, bounds.origin.y));
                            pb.line_to(point(x, bounds.origin.y + px(h)));
                            if let Ok(path) = pb.build() {
                                win.paint_path(path, grid_c.opacity(0.35));
                            }
                        }

                        if is_hp_view {
                            if let Some(comp) = &hp_comparison {
                                if ui_layers.show_individual_filters {
                                    for bcurve in &hp_band_curves {
                                        Self::paint_eq_response_curve(
                                            win,
                                            bounds,
                                            bcurve,
                                            -range_db,
                                            range_db,
                                            1.1,
                                            hsla_from_rgb_u8(167, 139, 250, 0.55),
                                            false,
                                        );
                                    }
                                }
                                if ui_layers.show_target_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.target,
                                        -range_db,
                                        range_db,
                                        1.6,
                                        hsla_from_rgb_u8(148, 163, 184, 0.85),
                                        true,
                                    );
                                }
                                if ui_layers.show_measured_source {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.source,
                                        -range_db,
                                        range_db,
                                        1.8,
                                        hsla_from_rgb_u8(56, 189, 248, 0.92),
                                        false,
                                    );
                                }
                                if ui_layers.show_combined_filter {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.combined_filter,
                                        -range_db,
                                        range_db,
                                        2.0,
                                        hsla_from_rgb_u8(245, 158, 11, 0.95),
                                        true,
                                    );
                                }
                                if ui_layers.show_corrected_response {
                                    Self::paint_eq_response_curve(
                                        win,
                                        bounds,
                                        &comp.corrected,
                                        -range_db,
                                        range_db,
                                        2.6,
                                        hsla_from_rgb_u8(52, 211, 153, 0.98),
                                        false,
                                    );
                                }
                            }
                        } else {
                            eq_spectrum::paint(win, bounds, &spectrum_frame, false, hsla_from_rgb_u8(59, 130, 246, 1.));
                            for (idx, points) in individual_curves.iter().enumerate() {
                                let (r, g, b) = band_colors[idx % band_colors.len()];
                                let selected = selected_on_curve.contains(&idx);
                                let enabled = bands_copy[idx].enabled;
                                if enabled {
                                    let baseline = bounds.origin.y + px(h * 0.5);
                                    let mut polygon = vec![point(bounds.origin.x, baseline)];
                                    polygon.extend(points.iter().map(|p| point(
                                        bounds.origin.x + px(w * freq_to_log_ratio(p.frequency) as f32),
                                        bounds.origin.y + px(h * (1. - gain_to_unit_ratio(p.db, -range_db, range_db) as f32)),
                                    )));
                                    polygon.push(point(bounds.origin.x + px(w), baseline));
                                    let mut fill = PathBuilder::fill();
                                    fill.add_polygon(&polygon, true);
                                    if let Ok(path) = fill.build() {
                                        win.paint_path(path, hsla_from_rgb_u8(r, g, b, if selected { 0.31 } else { 0.16 }));
                                    }
                                }
                                Self::paint_eq_response_curve(win, bounds, points, -range_db, range_db,
                                    if selected { 1.4 } else { 1. },
                                    hsla_from_rgb_u8(r, g, b, if !enabled { 0.28 } else if selected { 1. } else { 0.63 }),
                                    !enabled);
                            }
                            Self::paint_eq_response_curve(
                                win,
                                bounds,
                                &curve,
                                -range_db,
                                range_db,
                                1.8,
                                hsla_from_rgb_u8(116, 148, 184, 0.78),
                                false,
                            );

                            for (idx, band) in bands_copy.iter().enumerate() {
                                let (cr, cg, cb) = band_colors[idx % band_colors.len()];
                                let cx_f = f32::from(bounds.origin.x)
                                    + w * freq_to_log_ratio(band.frequency) as f32;
                                let cy_f = f32::from(bounds.origin.y)
                                    + h * (1.0 - gain_to_unit_ratio(if band.filter_type.uses_gain() { band.gain } else { 0. }, -range_db, range_db) as f32);
                                if selected_on_curve.contains(&idx) {
                                    let halo = circle_pts(cx_f, cy_f, 10.5);
                                    let mut hpb = PathBuilder::fill();
                                    hpb.add_polygon(&halo, true);
                                    if let Ok(path) = hpb.build() {
                                        win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.28));
                                    }
                                }
                                let dot = circle_pts(cx_f, cy_f, if selected_on_curve.contains(&idx) { 6.5 } else { 5.0 });
                                let mut dpb = PathBuilder::fill();
                                dpb.add_polygon(&dot, true);
                                if let Ok(path) = dpb.build() {
                                    win.paint_path(path, hsla_from_rgb_u8(cr, cg, cb, 0.85));
                                }
                            }


                        }
                    },
                )
                .size_full(),
            )
            .when(!is_hp_view && model.overview.fft_enabled, |this| this.child(
                div().absolute().inset_0().children([(0.04, "+10 dB".to_owned()), (0.34, format!("{} dB", 10 - spectrum_range as i32 / 2)), (0.92, format!("{} dB", 10 - spectrum_range as i32))].into_iter().map(|(top, label)| div().absolute().left(px(6.)).top(gpui::relative(top)).text_size(px(8.)).text_color(muted).child(label)))
            ))
            .when(!is_hp_view, |this| this.child(eq_parameter_edit::input_layer(parameter_editor.clone(), format!("{}-peq", self.id), ink.into(), pal.primary, window, cx)));


        let render_knob = |key: &'static str, parameter: eq_parameter_knob::Parameter, value: f64| {
            let preview = parameter_editor.clone(); let commit = parameter_editor.clone();
            div().child(eq_parameter_knob::Knob {
                id: format!("{}-knob-{key}-{sel_idx}", self.id), parameter, value,
                disabled: sel_band.is_none() || (parameter == eq_parameter_knob::Parameter::Gain && !sel_band.as_ref().is_some_and(|b| b.filter_type.uses_gain())),
                surface: pal.card_bg, raised: pal.card_bg, ink: ink.into(), accent: pal.primary,
                preview: Rc::new(move |value, w, cx| {
                    preview.update(cx, |s, _| {
                        if let Some(value) = value { s.preview_patch(sel_idx, eq_parameter_edit::Patch::number(parameter, value), w); }
                        else { s.preview = None; s.knob_base = None; }
                    });
                }),
                commit: Rc::new(move |value, w, cx| commit.update(cx, |s, cx| s.edit(sel_idx, eq_parameter_edit::Patch::number(parameter, value), w, cx))),
            })
        };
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
            .h(px(16.0))
            .text_size(px(9.5))
            .text_color(muted);
        for &(freq, label) in x_ticks {
            let ratio = freq_to_log_ratio(freq) as f32;
            let shift = if freq <= 21.0 {
                px(0.0)
            } else if freq >= 19_000.0 {
                px(-18.0)
            } else {
                px(-8.0)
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

        let add = on_eq_op.clone();
        let band_table = div().w_full().flex().flex_col()
            .child(div().flex().items_center().justify_between().px(px(16.)).py(px(10.)).text_size(px(12.)).text_color(ink)
                .child(crate::l(locale, "手动 EQ 频段 · 不含 OPRA 补偿", "Manual EQ Bands · Excludes OPRA"))
                .child(BohrButton::new(format!("{}-peq-add-band", self.id), crate::l(locale, "+ 添加频段", "+ Add band")).size(BohrButtonSize::Sm).disabled(model.eq_bands.len() >= 32).on_click(move |_, w, cx| {if let Some(cb) = &add {cb(DspEqOp::AddBand, w, cx);}})))
            .child(eq_parameter_edit::band_table(parameter_editor.clone(), &self.id.to_string(), pal, locale, window, cx));

        div().flex().flex_col().w_full().px(px(28.0)).gap(px(12.))
            .child(self.render_opra_browser(pal, locale, window, cx))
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
                // Parametric top toolbar (`↺ ↻ [A] B A→B [图形 | 参数]` | `[选择预设 ⌄]` | `[⏻ 已旁路] ⋯`)
                .child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(10.0))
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
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-undo",
                                            self.id
                                        ))))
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
                                            "{}-peq-redo",
                                            self.id
                                        ))))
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
                                    let on_ab_a = on_ab_branch.clone();
                                    let active_a = !model.audition.active
                                        || model.audition.branch == AuditionBranchView::RawA;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-a",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active_a { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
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
                                    let on_ab_b = on_ab_branch.clone();
                                    let active_b = model.audition.active
                                        && model.audition.branch == AuditionBranchView::ProcessedB;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-b",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active_b { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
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
                                    let on_ab_t = on_tog_aud.clone();
                                    let is_ab = model.audition.active;
                                    let audit_id = format!("{}-peq-audition", self.id);
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(audit_id.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-ab-tog",
                                            self.id
                                        ))))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if is_ab { rgba(0x3b82f628) } else { rgba(0x00000000) })
                                        .text_size(px(11.0))
                                        .text_color(if is_ab { rgb(0x60a5fa) } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ab_t {
                                                cb(!is_ab, w, a);
                                            }
                                        })
                                        .child("A → B")
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .p(px(2.0))
                                        .rounded(px(7.0))
                                        .bg(subtle_bg)
                                        .border_1()
                                        .border_color(border_c)
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-to-gr",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .text_size(px(11.5))
                                                .text_color(muted)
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
                                                    "{}-peq-stay",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(rgba(0xffffff16))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_param {
                                                        cb(EqMode::Parametric, w, a);
                                                    }
                                                })
                                                .child(crate::l(locale, "参数", "Parametric")),
                                        ),
                                ),
                        )
                        .child({
                            let on_drop = on_tog_drop.clone();
                            let on_cyc = on_pre_cycle.clone();
                            let next_id = next_preset_id.clone();
                            let audit_id = format!("{}-peq-preset", self.id);
                            let id_rec = audit_id.clone();
                            let label = crate::l(locale, "选择预设  ⌄", "Select preset  ⌄").to_string();
                            div().flex().flex_col().child(div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(id_rec.clone(), b, cx);
                                })
                                .id(ElementId::Name(SharedString::from(audit_id)))
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(ink.opacity(0.05))
                                .border_1()
                                .border_color(gpui::Hsla::transparent_black())
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .cursor_pointer()
                                .role(gpui::Role::Button).tab_index(0).aria_label(label.clone()).aria_expanded(show_peq_preset)
                                .hover(|d|d.bg(subtle_bg)).focus_visible(|d|d.border_color(pal.primary))
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_drop {
                                        cb((!show_peq_preset).then(|| "peq-preset".into()), w, a);
                                    } else if let Some(cb) = &on_cyc {
                                        cb(next_id.clone(), w, a);
                                    }
                                })
                                .child(label)).when(show_peq_preset, |el|el.child(self.render_eq_catalog(&eq_ui, &eq_ui_snap, panel_bg, border_c, locale)))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child({
                                    let on_tog_eq = on_tog_eq.clone();
                                    let audit_id = format!("{}-peq-bypass", self.id);
                                    let id_rec = audit_id.clone();
                                    let eq_on = model.eq_enabled;
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(id_rec.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(audit_id)))
                                        .text_size(px(11.5))
                                        .text_color(if eq_on { ink } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_tog_eq {
                                                cb(eq_next, w, a);
                                            }
                                        })
                                        .child(if eq_on {
                                            crate::l(locale, "⏻  已开启", "⏻  On")
                                        } else {
                                            crate::l(locale, "⏻  已旁路", "⏻  Bypassed")
                                        })
                                })
                                .child({
                                    let on_drop = on_tog_drop.clone();
                                    let audit_id = format!("{}-peq-more", self.id);
                                    let id_rec = audit_id.clone();
                                    div()
                                        .on_children_prepainted(move |b, _, cx| {
                                            crate::audit::record(id_rec.clone(), b, cx);
                                        })
                                        .id(ElementId::Name(SharedString::from(audit_id)))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_drop {
                                                cb((!show_peq_more).then(|| "peq-more".into()), w, a);
                                            }
                                        })
                                        .child("⋯")
                                }),
                        ),
                )
                .when(show_peq_more, |this| {
                    let eq_save_tog = eq_ui.clone();
                    let on_pre_flat = on_pre_cycle.clone();
                    let on_add_b = on_eq_op.clone();
                    let on_close = on_tog_drop.clone();
                    let on_close2 = on_tog_drop.clone();
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-save", self.id),
                                    crate::l(locale, "另存为预设", "Save as preset"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        eq_save_tog.update(a, |st, cx| {
                                            st.saving_preset = true;
                                            if st.preset_draft_name.is_empty() {
                                                st.preset_draft_name.clear();
                                            }
                                            cx.notify();
                                        });
                                        if let Some(cb) = &on_close {
                                            cb(None, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-reset", self.id),
                                    crate::l(locale, "重置为平坦", "Reset to flat"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_pre_flat {
                                            cb("flat".to_string(), w, a);
                                        }
                                        if let Some(cb) = &on_close2 {
                                            cb(None, w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-more-add", self.id),
                                    crate::l(locale, "+ 添加频段", "+ Add band"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_add_b {
                                            cb(DspEqOp::AddBand, w, a);
                                        }
                                    }),
                            ),
                    )
                })
                .when(eq_ui_snap.saving_preset, |this| {
                    let eq_in = eq_ui.clone();
                    let eq_ok = eq_ui.clone();
                    let eq_no = eq_ui.clone();
                    let on_save = on_eq_op.clone();
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().child(
                                    BohrInput::new(
                                        format!("{}-peq-save-input", self.id),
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
                                    format!("{}-peq-save-ok", self.id),
                                    crate::l(locale, "保存", "Save"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, w, a| {
                                        let name = eq_ok.read(a).preset_draft_name.trim().to_string();
                                        if !name.is_empty()
                                            && let Some(cb) = &on_save
                                        {
                                            cb(DspEqOp::SavePreset(name), w, a);
                                        }
                                        eq_ok.update(a, |st, cx| {
                                            st.saving_preset = false;
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-peq-save-no", self.id),
                                    crate::l(locale, "取消", "Cancel"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, _, a| {
                                        eq_no.update(a, |st, cx| {
                                            st.saving_preset = false;
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                })
                // Main split: Left interactive canvas + Right BAND 01 knob inspector
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .border_b_1()
                        .border_color(border_c)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(px(16.0))
                                .border_r_1()
                                .border_color(border_c)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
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
                                                        .text_size(px(11.5))
                                                        .text_color(muted)
                                                        .child(if locale.is_en() {
                                                            format!(
                                                                "{} / 32 bands",
                                                                model.eq_bands.len()
                                                            )
                                                        } else {
                                                            format!(
                                                                "{} / 32 频段",
                                                                model.eq_bands.len()
                                                            )
                                                        }),
                                                )
                                                .child({
                                                    let on_tog = on_tog_eq.clone();
                                                    let eq_on = model.eq_enabled;
                                                    div()
                                                        .id(ElementId::Name(SharedString::from(format!(
                                                            "{}-peq-badge-bypass",
                                                            self.id
                                                        ))))
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(subtle_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(if eq_on { ink } else { muted })
                                                        .cursor_pointer()
                                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                            if let Some(cb) = &on_tog {
                                                                cb(!eq_on, w, a);
                                                            }
                                                        })
                                                        .child(if eq_on {
                                                            crate::l(locale, "EQ 已启用", "EQ Active")
                                                        } else {
                                                            crate::l(locale, "EQ 已旁路", "EQ Bypassed")
                                                        })
                                                })
                                                .when(!is_hp_view, |this| {
                                                    let eq_cp = eq_ui.clone();
                                                    let preamp_cp = model.eq_preamp_db;
                                                    let bands_cp = model.eq_bands.clone();
                                                    let eq_pa = eq_ui.clone();
                                                    let has_clip = eq_ui_snap.clipboard.is_some();
                                                    let on_apply_snap = on_eq_op.clone();
                                                    this.child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-peq-copy",
                                                                self.id
                                                            ))))
                                                            .px(px(8.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(subtle_bg)
                                                            .text_size(px(10.5))
                                                            .text_color(ink)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                                                let bands_cp = bands_cp.clone();
                                                                eq_cp.update(a, |st, cx| {
                                                                    st.clipboard = Some((preamp_cp, bands_cp));
                                                                    cx.notify();
                                                                });
                                                            })
                                                            .child(crate::l(locale, "复制", "Copy")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-peq-paste",
                                                                self.id
                                                            ))))
                                                            .px(px(8.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(subtle_bg)
                                                            .text_size(px(10.5))
                                                            .text_color(if has_clip { ink } else { muted })
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                                if let Some((pre, bands)) = eq_pa.read(a).clipboard.clone()
                                                                    && let Some(cb) = &on_apply_snap
                                                                {
                                                                    cb(DspEqOp::ApplySnapshot(pre, bands), w, a);
                                                                }
                                                            })
                                                            .child(crate::l(locale, "粘贴", "Paste")),
                                                    )
                                                }),
                                        )
                                        .child({
                                            let eq_rng = eq_ui.clone();
                                            let rng_label = if range_db >= 20.0 { "±24 dB  ⌄" } else { "±12 dB  ⌄" };
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-range",
                                                    self.id
                                                ))))
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .bg(subtle_bg)
                                                .border_1()
                                                .border_color(border_c)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, _, a| {
                                                    eq_rng.update(a, |st, cx| {
                                                        st.display_range_db = if st.display_range_db >= 20.0 {
                                                            12.0
                                                        } else {
                                                            24.0
                                                        };
                                                        cx.notify();
                                                    });
                                                })
                                                .child(rng_label)
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_stretch()
                                        .h(px(240.0))
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .h_full()
                                                .border_1()
                                                .border_color(border_c)
                                                .child(plot_canvas),
                                        )
                                        .child({
                                            let mut axis = div()
                                                .w(px(28.0))
                                                .h_full()
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .text_size(px(9.5))
                                                .text_color(muted);
                                            let ticks = if range_db >= 20.0 {
                                                ["+24", "+16", "+8", "0", "-8", "-16", "-24"]
                                            } else {
                                                ["+12", "+8", "+4", "0", "-4", "-8", "-12"]
                                            };
                                            for t in ticks {
                                                axis = axis.child(t);
                                            }
                                            axis
                                        })
                                        .child(
                                            div()
                                                .w(px(10.0))
                                                .h_full()
                                                .rounded_full()
                                                .bg(rgba(0xffffff0a)),
                                        ),
                                )
                                .child(x_axis)
                                .when(is_hp_view, |this| {
                                    this.child(self.render_headphone_fr_legend("peq", &eq_ui, &eq_ui_snap, pal, locale))
                                })
                                .when(!is_hp_view, |this| {
                                    this.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "拖动节点 · Ctrl/⌘ 多选 · Shift 连选 · 拖空白框选",
                                                "Drag nodes to adjust frequency and gain",
                                            ))
                                            .child(if locale.is_en() {
                                                format!(
                                                    "BAND {:02} selected · Use knobs or table below to fine-tune",
                                                    sel_idx + 1
                                                )
                                            } else {
                                                format!(
                                                    "已选 {} · 双击空白添加",
                                                    selected_bands.len()
                                                )
                                            }),
                                    )
                                }),
                        )
                        // Right BAND 01 Rotary Knob Inspector
                        .child(
                            div()
                                .w(px(274.0))
                                .flex_shrink_0()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .when(!show_inspector || is_hp_view, |d| d.hidden())
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(div().w(px(16.0)))
                                        .child({
                                            let b_opt = sel_band.clone();
                                            let on_tog = on_upd_band.clone();
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-insp-en",
                                                    self.id
                                                ))))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(if sel_enabled { rgb(0x60a5fa) } else { muted })
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(mut b) = b_opt.clone()
                                                        && let Some(cb) = &on_tog
                                                    {
                                                        b.enabled = !b.enabled;
                                                        cb(sel_idx, b, w, a);
                                                    }
                                                })
                                                .child(format!("⏻  BAND {:02}", sel_idx + 1))
                                        })
                                        .child({
                                            let on_rm = on_eq_op.clone();
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-insp-rm",
                                                    self.id
                                                ))))
                                                .p(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_rm {
                                                        cb(DspEqOp::RemoveBand(sel_idx), w, a);
                                                    }
                                                })
                                                .child(ui_svg_icon(ui_svgs::TRASH, px(13.0), muted))
                                        }),
                                )
                                .child({
                                    let id = format!("{}-peq-insp-filter", self.id);
                                    let open = parameter_editor.read(cx).dropdown.as_deref() == Some(id.as_str());
                                    let band = sel_band.clone().unwrap_or_else(|| EqBandModel::peak(1000., 0., 1.));
                                    div().w(px(118.)).mx_auto().child(eq_parameter_edit::filter(parameter_editor.clone(), id, sel_idx, &band, pal, locale).disabled(sel_band.is_none()).open(open).w_full())
                                })
                                .child(
                                    div()
                                        .mx_auto()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child(crate::l(
                                            locale,
                                            "上下拖动或滚轮调节 · Shift 精调 · 方向键微调",
                                            "Drag or scroll · Shift for precision · Arrow keys",
                                        )),
                                )
                                .child(div().w_full().h(px(1.0)).bg(border_c))
                                .child({
                                    let b_fd = sel_band.clone();
                                    let b_fu = sel_band.clone();
                                    let b_gd = sel_band.clone();
                                    let b_gu = sel_band.clone();
                                    let b_qd = sel_band.clone();
                                    let b_qu = sel_band.clone();
                                    let on_fd = on_upd_band.clone();
                                    let on_fu = on_upd_band.clone();
                                    let on_gd = on_upd_band.clone();
                                    let on_gu = on_upd_band.clone();
                                    let on_qd = on_upd_band.clone();
                                    let on_qu = on_upd_band.clone();
                                    let wrap_knob = |key: &'static str,
                                                     knob: gpui::Div,
                                                     dn: Box<dyn Fn(&mut Window, &mut App)>,
                                                     up: Box<dyn Fn(&mut Window, &mut App)>| {
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(knob)
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-knob-{key}-dn",
                                                                self.id
                                                            ))))
                                                            .px(px(6.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| dn(w, a))
                                                            .child("−"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(ElementId::Name(SharedString::from(format!(
                                                                "{}-knob-{key}-up",
                                                                self.id
                                                            ))))
                                                            .px(px(6.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(subtle_bg)
                                                            .border_1()
                                                            .border_color(border_c)
                                                            .text_size(px(10.5))
                                                            .text_color(muted)
                                                            .cursor_pointer()
                                                            .on_mouse_down(MouseButton::Left, move |_, w, a| up(w, a))
                                                            .child("+"),
                                                    ),
                                            )
                                    };
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_start()
                                        .gap(px(8.0))
                                        .child(wrap_knob(
                                            "freq",
                                            render_knob(
                                                "freq", eq_parameter_knob::Parameter::Frequency, sel_freq,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_fd.clone()
                                                    && let Some(cb) = &on_fd
                                                {
                                                    b.frequency = eq_parameter_knob::Parameter::Frequency.nudge(b.frequency,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_fu.clone()
                                                    && let Some(cb) = &on_fu
                                                {
                                                    b.frequency = eq_parameter_knob::Parameter::Frequency.nudge(b.frequency,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                        .child(wrap_knob(
                                            "gain",
                                            render_knob(
                                                "gain", eq_parameter_knob::Parameter::Gain, sel_gain,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_gd.clone()
                                                    && let Some(cb) = &on_gd
                                                {
                                                    b.gain = eq_parameter_knob::Parameter::Gain.nudge(b.gain,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_gu.clone()
                                                    && let Some(cb) = &on_gu
                                                {
                                                    b.gain = eq_parameter_knob::Parameter::Gain.nudge(b.gain,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                        .child(wrap_knob(
                                            "q",
                                            render_knob(
                                                "q", eq_parameter_knob::Parameter::Q, sel_q,
                                            ),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_qd.clone()
                                                    && let Some(cb) = &on_qd
                                                {
                                                    b.q = eq_parameter_knob::Parameter::Q.nudge(b.q,-1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                            Box::new(move |w, a| {
                                                if let Some(mut b) = b_qu.clone()
                                                    && let Some(cb) = &on_qu
                                                {
                                                    b.q = eq_parameter_knob::Parameter::Q.nudge(b.q,1.,false);
                                                    cb(sel_idx, b, w, a);
                                                }
                                            }),
                                        ))
                                }),
                        ),
                )
                // Analyzer / DSP Sync strip
                .child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(10.0))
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
                                .child({
                                    let on_ov = on_ov_op.clone();
                                    let fft_on = model.overview.fft_enabled;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-fft",
                                            self.id
                                        ))))
                                        .text_color(if fft_on { rgb(0x60a5fa) } else { muted })
                                        .font_weight(FontWeight::BOLD)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_ov {
                                                cb(DspOverviewOp::ToggleFft(!fft_on), w, a);
                                            }
                                        })
                                        .child(if fft_on {
                                            crate::l(locale, "∿  分析器  开", "∿  Analyzer On")
                                        } else {
                                            crate::l(locale, "∿  分析器  关", "∿  Analyzer Off")
                                        })
                                })
                                .when(!is_hp_view && model.overview.fft_enabled, |d| d.child(eq_spectrum::controls(spectrum_state.clone(), &format!("{}-peq", self.id), model, on_ov_op.clone(), pal, locale, cx)))
                                .child({
                                    let on_view = on_eq_op.clone();
                                    let active = effective_view == EqResponseView::Dsp;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-resp-dsp",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active { rgba(0xffffff12) } else { rgba(0x00000000) })
                                        .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                        .text_color(if active { ink } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_view {
                                                cb(DspEqOp::SetResponseView(EqResponseView::Dsp), w, a);
                                            }
                                        })
                                        .child(crate::l(locale, "DSP 响应", "DSP Response"))
                                })
                                .child({
                                    let on_view = on_eq_op.clone();
                                    let active = is_hp_view;
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-resp-hp",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(if active { rgba(0xffffff12) } else { rgba(0x00000000) })
                                        .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                        .text_color(if active { ink } else { muted })
                                        .when(!has_fr, |this| this.opacity(0.42).cursor_default())
                                        .when(has_fr, |this| {
                                            this.cursor_pointer().on_mouse_down(
                                                MouseButton::Left,
                                                move |_, w, a| {
                                                    if let Some(cb) = &on_view {
                                                        cb(
                                                            DspEqOp::SetResponseView(
                                                                EqResponseView::Headphone,
                                                            ),
                                                            w,
                                                            a,
                                                        );
                                                    }
                                                },
                                            )
                                        })
                                        .child(crate::l(locale, "耳机频响", "Headphone FR"))
                                })
                                .child({
                                    let on_csv = on_eq_op.clone();
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-autoeq-csv",
                                            self.id
                                        ))))
                                        .cursor_pointer()
                                        .text_color(rgb(0x60a5fa))
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &on_csv {
                                                cb(DspEqOp::ImportAutoEqCsv, w, a);
                                            }
                                        })
                                        .child(crate::l(locale, "导入 AutoEq CSV", "Import AutoEq CSV"))
                                })
                                .when_some(model.headphone_fr.as_ref(), |this, fr| {
                                    let on_clear = on_eq_op.clone();
                                    this.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgba(0xffffff08))
                                            .text_size(px(10.5))
                                            .text_color(ink)
                                            .child(if locale.is_en() {
                                                format!(
                                                    "{} · AutoEq {} col",
                                                    fr.source_name,
                                                    fr.source_column.localized_label(locale)
                                                )
                                            } else {
                                                format!(
                                                    "{} · AutoEq {} 列",
                                                    fr.source_name,
                                                    fr.source_column.label()
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(SharedString::from(format!(
                                                "{}-peq-autoeq-clear",
                                                self.id
                                            ))))
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(rgba(0xffffff08))
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                if let Some(cb) = &on_clear {
                                                    cb(DspEqOp::ClearAutoEqCsv, w, a);
                                                }
                                            })
                                            .child(crate::l(locale, "清除", "Clear")),
                                    )
                                })
                                .child({
                                    let on_ap = on_eq_op.clone();
                                    let is_auto = model.eq_auto_preamp;
                                    let rec=format!("{}-peq-auto-preamp",self.id);
                                    div()
                                        .on_children_prepainted(move|b,_,cx|crate::audit::record(rec.clone(),b,cx))
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{}-peq-auto-preamp",
                                            self.id
                                        ))))
                                        .cursor_pointer()
                                        .text_color(if is_auto { rgb(0x60a5fa) } else { muted })
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            let next = !is_auto;
                                            if let Some(cb) = &on_ap {
                                                cb(DspEqOp::ToggleAutoPreamp(next), w, a);
                                            }
                                        })
                                        .child(if is_auto {
                                            crate::l(locale, "●  自动补偿", "●  Auto Preamp")
                                        } else {
                                            crate::l(locale, "○  自动补偿", "○  Auto Preamp")
                                        })
                                })
                                .child({
                                    let on_pre_dn = on_preamp.clone();
                                    let on_pre_up = on_preamp.clone();
                                    let cur_pre = model.eq_preamp_db;
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-pre-dn",
                                                    self.id
                                                ))))
                                                .px(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_pre_dn {
                                                        cb((cur_pre - 0.5).clamp(EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB), w, a);
                                                    }
                                                })
                                                .child("−"),
                                        )
                                        .child(if locale.is_en() {
                                            format!("Preamp  {:.1}  dB", (cur_pre * 10.).round() / 10.)
                                        } else {
                                            format!("前级  {:.1}  dB", (cur_pre * 10.).round() / 10.)
                                        })
                                        .child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "{}-peq-pre-up",
                                                    self.id
                                                ))))
                                                .px(px(4.0))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                                    if let Some(cb) = &on_pre_up {
                                                        cb((cur_pre + 0.5).clamp(EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB), w, a);
                                                    }
                                                })
                                                .child("+"),
                                        )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(0x4ade80))
                                .child(crate::l(locale, "•  DSP 已同步", "•  DSP Synced")),
                        ),
                )
                .when_some(model.fr_import_error.as_ref(), |this, err| {
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(border_c)
                            .text_size(px(11.0))
                            .text_color(rgb(0xf87171))
                            .child(err.clone()),
                    )
                })
                .child(band_table),
        )
    }
}
