use super::*;

impl AudioWorkspaceView {
    pub(super) fn paint_eq_response_curve(
        win: &mut Window,
        bounds: Bounds<Pixels>,
        points: &[EqResponsePoint],
        min_db: f64,
        max_db: f64,
        stroke_px: f32,
        color: gpui::Hsla,
        dashed: bool,
    ) {
        if points.len() < 2 {
            return;
        }
        let width = f32::from(bounds.size.width).max(1.0);
        let height = f32::from(bounds.size.height).max(1.0);
        let mut pb = PathBuilder::stroke(px(stroke_px));
        if dashed {
            pb = pb.dash_array(&[px(5.0), px(4.0)]);
        }
        for (i, pt) in points.iter().enumerate() {
            let x = bounds.origin.x + px(width * freq_to_log_ratio(pt.frequency) as f32);
            let y = bounds.origin.y
                + px(height * (1.0 - gain_to_unit_ratio(pt.db, min_db, max_db) as f32));
            let p = point(x, y);
            if i == 0 {
                pb.move_to(p);
            } else {
                pb.line_to(p);
            }
        }
        if let Ok(path) = pb.build() {
            win.paint_path(path, color);
        }
    }

    fn paint_fft_spectrum_curve(
        win: &mut Window,
        bounds: Bounds<Pixels>,
        bins: &[f64],
        sample_rate_hz: f64,
        stroke_px: f32,
        color: gpui::Hsla,
    ) {
        if bins.len() < 2 {
            return;
        }
        let w = f32::from(bounds.size.width).max(1.0);
        let h = f32::from(bounds.size.height).max(1.0);
        let nyquist = (sample_rate_hz * 0.5).max(EQ_MAX_FREQ_HZ);
        let mut pb = PathBuilder::stroke(px(stroke_px));
        let mut started = false;
        for (idx, &db) in bins.iter().enumerate() {
            let freq = (idx as f64 / (bins.len() - 1) as f64) * nyquist;
            if freq < EQ_MIN_FREQ_HZ {
                continue;
            }
            let x_r = freq_to_log_ratio(freq.min(EQ_MAX_FREQ_HZ)) as f32;
            let y_r = ((-db.clamp(-90.0, 0.0)) / 90.0) as f32;
            let pt = point(bounds.origin.x + px(w * x_r), bounds.origin.y + px(h * y_r));
            if !started {
                pb.move_to(pt);
                started = true;
            } else {
                pb.line_to(pt);
            }
        }
        if started && let Ok(path) = pb.build() {
            win.paint_path(path, color);
        }
    }

    pub(super) fn render_headphone_fr_legend(
        &self,
        prefix: &str,
        eq_ui: &gpui::Entity<EqUiLocalState>,
        snap: &EqUiLocalState,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let dark = pal.is_dark;
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let border_c = if dark { rgba(0xffffff14) } else { rgba(0x0f172a14) };
        let pill = |key: &str,
                    label: &str,
                    swatch: gpui::Rgba,
                    enabled: bool,
                    toggle: fn(&mut EqUiLocalState)| {
            let eq = eq_ui.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-{prefix}-legend-{key}",
                    self.id
                ))))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if enabled { border_c } else { rgba(0x00000000) })
                .bg(if enabled { rgba(0xffffff0a) } else { rgba(0x00000000) })
                .opacity(if enabled { 1.0 } else { 0.45 })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .text_size(px(10.5))
                .text_color(if enabled { ink } else { muted })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, a| {
                    eq.update(a, |st, cx| {
                        toggle(st);
                        cx.notify();
                    });
                })
                .child(div().w(px(12.0)).h(px(2.0)).bg(swatch))
                .child(label.to_string())
        };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(pill(
                        "source",
                        crate::l(locale, "源频响 M(f)", "Source M(f)"),
                        rgb(0x38bdf8),
                        snap.show_measured_source,
                        |st| st.show_measured_source = !st.show_measured_source,
                    ))
                    .child(pill(
                        "target",
                        crate::l(locale, "目标曲线 T(f)", "Target T(f)"),
                        rgb(0x94a3b8),
                        snap.show_target_response,
                        |st| st.show_target_response = !st.show_target_response,
                    ))
                    .child(pill(
                        "bands",
                        crate::l(locale, "单个滤波 Hn(f)", "Filter Hn(f)"),
                        rgb(0xa78bfa),
                        snap.show_individual_filters,
                        |st| st.show_individual_filters = !st.show_individual_filters,
                    ))
                    .child(pill(
                        "combined",
                        crate::l(locale, "合并滤波 H(f)", "Combined H(f)"),
                        rgb(0xf59e0b),
                        snap.show_combined_filter,
                        |st| st.show_combined_filter = !st.show_combined_filter,
                    ))
                    .child(pill(
                        "corrected",
                        crate::l(locale, "滤波结果 R(f)", "Result R(f)"),
                        rgb(0x34d399),
                        snap.show_corrected_response,
                        |st| st.show_corrected_response = !st.show_corrected_response,
                    )),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child(crate::l(
                        locale,
                        "R(f) = M(f) + H(f) · 排除数字前级 · 预计值，非校正后实测",
                        "R(f) = M(f) + H(f) · excludes digital preamp · predicted, not measured",
                    )),
            )
    }

    pub(super) fn render_eq_curve_canvas(
        &self,
        window: &mut Window,
        cx: &mut App,
        pal: &WorkspacePalette,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let model = &self.model;
        let response_color = if self.embedded_console { pal.primary } else { hsla_from_rgb_u8(56, 189, 248, 0.96) };
        let mark_color = if self.embedded_console { pal.primary } else { hsla_from_rgb_u8(37, 99, 235, 1.0) };
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0f172a14)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let eq_ui = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-ui", self.id))),
            cx,
            |_, _| EqUiLocalState::default(),
        );
        if !model.eq_last_created_id.is_empty() && eq_ui.read(cx).seen_created_id!=model.eq_last_created_id{
            eq_ui.update(cx,|st,_|{st.seen_created_id=model.eq_last_created_id.clone();st.preset_draft_name.clear();st.saving_preset=false;});
        }
        let eq_ui_snap = eq_ui.read(cx).clone();
        let has_fr = model.headphone_fr.is_some();
        let effective_view = if has_fr {
            model.eq_response_view
        } else {
            EqResponseView::Dsp
        };
        let is_hp_view = effective_view == EqResponseView::Headphone;

        let mut bands = model.eq_bands.clone();
        let mut preamp_db = model.eq_preamp_db;
        if let Some(drag) = eq_ui_snap.fader_drag {
            drag.preview(&mut bands, &mut preamp_db);
        }
        let curve = compute_composite_response(
            &bands,
            preamp_db,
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
                    &bands,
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
                    bands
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
        let mode = model.eq_mode;
        let grid_color = pal.card_border;

        let drag_state = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-eq-canvas-drag", self.id))),
            cx,
            |_, _| EqCurveDragState::default(),
        );
        let b_slot = drag_state.read(cx).bounds.clone();
        let d_slot = drag_state.read(cx).dragging_band.clone();
        let b_down = b_slot.clone();
        let d_down = d_slot.clone();
        let d_up = d_slot.clone();
        let d_out = d_slot.clone();

        let bands_for_down = model.eq_bands.clone();
        let bands_for_move = model.eq_bands.clone();
        let on_sel_band = self.actions.on_select_eq_band.clone();
        let on_upd_band = self.actions.on_update_eq_band.clone();
        let on_upd_band_down = self.actions.on_update_eq_band.clone();

        let update_from_point = move |rect: &Bounds<Pixels>,
                                      pos: Point<Pixels>,
                                      _idx: usize,
                                      band: &EqBandModel|
              -> EqBandModel {
            let w = f32::from(rect.size.width).max(1.0) as f64;
            let h = f32::from(rect.size.height).max(1.0) as f64;
            let lx = (f32::from(pos.x - rect.origin.x) as f64 / w).clamp(0.0, 1.0);
            let ly = 1.0 - (f32::from(pos.y - rect.origin.y) as f64 / h).clamp(0.0, 1.0);
            let mut next = band.clone();
            if mode == EqMode::Parametric {
                next.frequency = log_ratio_to_freq(lx).round();
            }
            if effective_eq_filter_type(&next, mode).uses_gain() {
                next.gain =
                    (unit_ratio_to_gain(ly, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) * 10.0).round() / 10.0;
            }
            next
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
        let plot_canvas = div()
            .relative()
            .flex_1()
            .h(px(210.0))
            .border_1()
            .border_color(border_c)
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, win, _| {
                        *b_slot.lock() = bounds;
                        let width = f32::from(bounds.size.width).max(1.0);
                        let height = f32::from(bounds.size.height).max(1.0);

                        for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                            let y = bounds.origin.y
                                + px(height
                                    * (1.0
                                        - gain_to_unit_ratio(db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                            as f32));
                            let mut pb = PathBuilder::stroke(px(if db == 0.0 { 1.2 } else { 0.8 }));
                            pb.move_to(point(bounds.origin.x, y));
                            pb.line_to(point(bounds.origin.x + px(width), y));
                            if let Ok(path) = pb.build() {
                                win.paint_path(
                                    path,
                                    if db == 0.0 {
                                        grid_color.opacity(1.2)
                                    } else {
                                        grid_color.opacity(0.45)
                                    },
                                );
                            }
                        }

                        for freq in [
                            50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 16000.0,
                        ] {
                            let x = bounds.origin.x + px(width * freq_to_log_ratio(freq) as f32);
                            let mut pb = PathBuilder::stroke(px(0.8));
                            pb.move_to(point(x, bounds.origin.y));
                            pb.line_to(point(x, bounds.origin.y + px(height)));
                            if let Ok(path) = pb.build() {
                                win.paint_path(path, grid_color.opacity(0.45));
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
                                            EQ_GAIN_MIN_DB,
                                            EQ_GAIN_MAX_DB,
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
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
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
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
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
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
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
                                        EQ_GAIN_MIN_DB,
                                        EQ_GAIN_MAX_DB,
                                        2.6,
                                        hsla_from_rgb_u8(52, 211, 153, 0.98),
                                        false,
                                    );
                                }
                            }
                        } else {
                            Self::paint_eq_response_curve(
                                win,
                                bounds,
                                &curve,
                                EQ_GAIN_MIN_DB,
                                EQ_GAIN_MAX_DB,
                                2.0,
                                response_color,
                                false,
                            );

                            // Circular white-ringed blue handles matching `11_equalizer.png`
                            for band in &bands {
                                let cx_f = f32::from(bounds.origin.x)
                                    + width * freq_to_log_ratio(band.frequency) as f32;
                                let cy_f = f32::from(bounds.origin.y)
                                    + height
                                        * (1.0
                                            - gain_to_unit_ratio(
                                                band.gain,
                                                EQ_GAIN_MIN_DB,
                                                EQ_GAIN_MAX_DB,
                                            ) as f32);
                                let outer = circle_pts(cx_f, cy_f, 6.0);
                                let mut pb_out = PathBuilder::fill();
                                pb_out.add_polygon(&outer, true);
                                if let Ok(path) = pb_out.build() {
                                    win.paint_path(path, mark_color);
                                }
                                let inner = circle_pts(cx_f, cy_f, 2.8);
                                let mut pb_in = PathBuilder::fill();
                                pb_in.add_polygon(&inner, true);
                                if let Ok(path) = pb_in.build() {
                                    win.paint_path(path, hsla_from_rgb_u8(255, 255, 255, 1.0));
                                }
                            }
                        }

                        if !is_hp_view {
                            let b_evt = b_slot.clone();
                            let d_evt = d_slot.clone();
                            let bands_evt = bands_for_move.clone();
                            let cb_evt = on_upd_band.clone();
                            win.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, a| {
                                if phase == DispatchPhase::Bubble && ev.dragging() {
                                    if let Some(band_idx) = *d_evt.lock() {
                                        if let Some(band) = bands_evt.get(band_idx) {
                                            let rect = *b_evt.lock();
                                            let next =
                                                update_from_point(&rect, ev.position, band_idx, band);
                                            if let Some(cb) = &cb_evt {
                                                cb(band_idx, next, w, a);
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    },
                )
                .size_full(),
            )
            .when(!is_hp_view, |this| {
                this.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, a| {
                    let rect = *b_down.lock();
                    let rw = f32::from(rect.size.width).max(1.0) as f64;
                    let rh = f32::from(rect.size.height).max(1.0) as f64;
                    let click_x =
                        (f32::from(ev.position.x - rect.origin.x) as f64 / rw).clamp(0.0, 1.0);
                    let click_y = 1.0
                        - (f32::from(ev.position.y - rect.origin.y) as f64 / rh).clamp(0.0, 1.0);

                    if let Some((best_idx, _)) =
                        bands_for_down.iter().enumerate().min_by(|(_, a), (_, b)| {
                            let da = (freq_to_log_ratio(a.frequency) - click_x).hypot(
                                gain_to_unit_ratio(a.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                    - click_y,
                            );
                            let db = (freq_to_log_ratio(b.frequency) - click_x).hypot(
                                gain_to_unit_ratio(b.gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
                                    - click_y,
                            );
                            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                        })
                    {
                        *d_down.lock() = Some(best_idx);
                        if let Some(cb) = &on_sel_band {
                            cb(best_idx, w, a);
                        }
                        if let Some(band) = bands_for_down.get(best_idx) {
                            let next = update_from_point(&rect, ev.position, best_idx, band);
                            if let Some(cb) = &on_upd_band_down {
                                cb(best_idx, next, w, a);
                            }
                        }
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, _| {
                    *d_up.lock() = None;
                })
                .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, _| {
                    *d_out.lock() = None;
                })
            });

        let y_axis = div()
            .w(px(30.0))
            .h(px(210.0))
            .pr(px(6.0))
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .text_size(px(10.0))
            .text_color(muted)
            .child("+18")
            .child("+12")
            .child("+6")
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child("0"),
            )
            .child("-6")
            .child("-12")
            .child("-18");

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
            .ml(px(30.0))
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

        let on_eq_op = self.actions.on_eq_op.clone();
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .p(px(2.0))
                                    .rounded(px(7.0))
                                    .bg(rgba(0xffffff08))
                                    .border_1()
                                    .border_color(border_c)
                                    .child({
                                        let on_view = on_eq_op.clone();
                                        let active = effective_view == EqResponseView::Dsp;
                                        let audit_id = format!("{}-eq-resp-dsp", self.id);
                                        let id_rec = audit_id.clone();
                                        div()
                                            .on_children_prepainted(move |b, _, cx| {
                                                crate::audit::record(id_rec.clone(), b, cx);
                                            })
                                            .id(ElementId::Name(SharedString::from(audit_id)))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(if active { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                            .text_size(px(11.5))
                                            .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                            .text_color(if active { rgb(0x60a5fa) } else { muted })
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
                                        let audit_id = format!("{}-eq-resp-hp", self.id);
                                        let id_rec = audit_id.clone();
                                        div()
                                            .on_children_prepainted(move |b, _, cx| {
                                                crate::audit::record(id_rec.clone(), b, cx);
                                            })
                                            .id(ElementId::Name(SharedString::from(audit_id)))
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(if active { rgba(0x2563eb26) } else { rgba(0x00000000) })
                                            .text_size(px(11.5))
                                            .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                                            .text_color(if active { rgb(0x60a5fa) } else { muted })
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
                                    }),
                            )
                            .when_some(model.headphone_fr.as_ref(), |this, fr| {
                                let on_clear = on_eq_op.clone();
                                this.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(rgba(0xffffff08))
                                        .border_1()
                                        .border_color(border_c)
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
                                            "{}-eq-autoeq-clear",
                                            self.id
                                        ))))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(rgba(0xffffff08))
                                        .border_1()
                                        .border_color(border_c)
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
                            }),
                    )
                    .child({
                        let on_imp = on_eq_op.clone();
                        let audit_id = format!("{}-eq-autoeq-csv", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(mark_color)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_imp {
                                    cb(DspEqOp::ImportAutoEqCsv, w, a);
                                }
                            })
                            .child(crate::l(locale, "导入 AutoEq CSV", "Import AutoEq CSV"))
                    }),
            )
            .when_some(model.fr_import_error.as_ref(), |this, err| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(0xf87171))
                        .child(err.clone()),
                )
            })
            .child(if is_hp_view {
                self.render_headphone_fr_legend("eq", &eq_ui, &eq_ui_snap, pal, locale)
            } else {
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .items_center()
                    .gap(px(16.0))
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(14.0)).h(px(2.0)).bg(mark_color))
                            .child(crate::l(locale, "总 DSP 合成", "Combined DSP")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(14.0)).h(px(2.0)).bg(rgb(0x38bdf8)))
                            .child(crate::l(locale, "手动 EQ (含前级)", "Manual EQ (w/ preamp)")),
                    )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(y_axis)
                    .child(plot_canvas),
            )
            .child(x_axis)
    }
}
