//! The rack page: the draft bar, the scene pack and A/B panels, scenes as tiles, and the chain as
//! a line of stations beside the selected node's inspector.

use super::*;

impl AudioWorkspaceView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nova_rack(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let narrow = w.viewport_size().width.as_f32() < 1100.;
        let a = &self.actions;

        let open_ab = m.audition.active || m.open_dropdown.as_deref() == Some("audition-panel");
        let open_more = m.open_dropdown.as_deref() == Some("rack-more");

        // The draft bar.
        let (dot, status): (Hsla, String) = if !m.status_message.is_empty() {
            (if m.dirty { k.amber } else { k.green }, m.status_message.clone())
        } else if m.dirty {
            (k.amber, crate::l(locale, "未保存更改", "Unsaved changes").into())
        } else if m.ack_revision.is_some() {
            (k.green, crate::l(locale, "已保存", "Saved").into())
        } else {
            (k.green, crate::l(locale, "尚未读取效果链", "Chain not loaded yet").into())
        };
        let toggle_dd = |key: &'static str, open: bool| send(&a.on_toggle_dropdown, (!open).then(|| key.to_string()));
        let bar = div()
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
                    .gap(px(10.))
                    .min_w_0()
                    .child(div().size(px(9.)).flex_shrink_0().rounded_full().bg(dot))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(k.ink).truncate().child(status)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(Pill::icon(k, format!("{}-undo-btn", self.id), Glyph::Undo).dim(!m.can_undo).on_press(fire(&a.on_undo)))
                    .child(Pill::icon(k, format!("{}-redo-btn", self.id), Glyph::Redo).dim(!m.can_redo).on_press(fire(&a.on_redo)))
                    .child(Pill::new(k, "rack-revert", crate::l(locale, "还原", "Revert")).look(Look::Quiet).on_press(fire(&a.on_revert)))
                    .child(
                        Pill::new(k, format!("{}-ab-toggle-btn", self.id), crate::l(locale, "A/B 对比", "A/B Audition"))
                            .audit(format!("{}-audition-btn", self.id))
                            .glyph(Glyph::Sliders)
                            .lit(open_ab)
                            .on_press(toggle_dd("audition-panel", open_ab)),
                    )
                    .child(
                        Pill::new(k, format!("{}-tedsp-export", self.id), crate::l(locale, "导出 .tedsp", "Export .tedsp"))
                            .glyph(Glyph::Export)
                            .look(Look::Quiet)
                            .on_click(send(&a.on_tedsp_op, DspTedspOp::Export)),
                    )
                    .child(
                        Pill::new(k, format!("{}-tedsp-import", self.id), crate::l(locale, "导入 .tedsp", "Import .tedsp"))
                            .glyph(Glyph::Import)
                            .look(Look::Quiet)
                            .on_click(send(&a.on_tedsp_op, DspTedspOp::Import)),
                    )
                    .child(Pill::icon(k, format!("{}-more-btn", self.id), Glyph::More).lit(open_more).on_press(toggle_dd("rack-more", open_more)))
                    .child(
                        Pill::new(k, format!("{}-save-btn", self.id), crate::l(locale, "保存更改", "Save changes"))
                            .audit("rack-save")
                            .glyph(Glyph::Check)
                            .look(if m.dirty { Look::Solid } else { Look::Lit })
                            .on_press(fire(&a.on_apply)),
                    ),
            );

        let more_f = reveal(format!("{}-nova-more", self.id), open_more, f, w, cx);
        let more = open_more.then(|| {
            rise(
                card(k).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(14.))
                        .child(
                            div()
                                .size(px(40.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(k.tone)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph(Glyph::Stack, 17., k.hue)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .text_size(px(14.))
                                .text_color(k.ink)
                                .child(crate::l(locale, "场景包导入与导出 (.tedsp 含完整性校验)", "Scene pack import & export (.tedsp with integrity check)")),
                        )
                        .child(
                            Pill::new(k, format!("{}-more-tedsp-export", self.id), crate::l(locale, "导出场景包 (.tedsp)", "Export pack (.tedsp)"))
                                .glyph(Glyph::Export)
                                .on_click(send(&a.on_tedsp_op, DspTedspOp::Export)),
                        )
                        .child(
                            Pill::new(k, format!("{}-more-tedsp-import", self.id), crate::l(locale, "导入场景包 (.tedsp)", "Import pack (.tedsp)"))
                                .glyph(Glyph::Import)
                                .on_click(send(&a.on_tedsp_op, DspTedspOp::Import)),
                        ),
                ),
                more_f.out(0., 0.55),
                more_f.travel(10.),
            )
        });
        let ab_f = reveal(format!("{}-nova-ab-open", self.id), open_ab, f, w, cx);
        let audition = open_ab.then(|| rise(self.nova_audition(&ab_f, k, locale, w, cx), ab_f.out(0., 0.6), ab_f.travel(12.)));

        let scenes = self.nova_scenes(f, k, locale, w, cx);
        let chain = self.nova_chain(f, k, pal, locale, w, cx);
        let inspector = self.nova_inspector(k, pal, locale);
        let split = div()
            .w_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .items_start()
            .gap(px(18.))
            .child(rise(chain, f.out(0.3, 0.8), f.travel(18.)).when(!narrow, |d| d.w(px(372.)).flex_shrink_0()).when(narrow, |d| d.w_full()))
            .child(rise(inspector, f.out(0.36, 0.8), f.travel(18.)).flex_1().min_w_0().when(narrow, |d| d.w_full()));

        div()
            .px(px(crate::nova::margin(28.)))
            .flex()
            .flex_col()
            .gap(px(crate::nova::space(18.)))
            .child(rise(bar, f.out(0.16, 0.7), f.travel(12.)))
            .children(more)
            .children(audition)
            .child(rise(scenes, f.out(0.22, 0.8), f.travel(16.)))
            .child(split)
    }

    /// Equal-loudness A/B: the two branches as big tiles with the compensation between them.
    fn nova_audition(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let aud = &self.model.audition;
        let a = &self.actions;
        let en = locale.is_en();
        let branch_a = aud.branch == AuditionBranchView::RawA;
        let pick = glide(format!("{}-nova-ab", self.id), if branch_a { 0. } else { 1. }, 0.45, f, w, cx);
        let fmt_lufs = |v: Option<f64>| v.map(|n| format!("{n:.2} LUFS")).unwrap_or_else(|| "—".into());
        let fmt_tp = |v: Option<f64>| v.map(|n| format!("{n:.2} dBTP")).unwrap_or_else(|| "—".into());
        let can = aud.active && !aud.busy;
        let branch_tile = |id: String, letter: &'static str, label: &'static str, aria: &'static str, lit: f32, lufs: Option<f64>, tp: Option<f64>, act: Act| {
            let fg = mix(k.ink, white(), lit);
            let sub = mix(k.muted, white().opacity(0.78), lit);
            let audit = id.clone();
            let el = div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                .id(key(id))
                .flex_1()
                .min_w(px(180.))
                .p(px(20.))
                .rounded(crate::nova::rad(24.))
                .bg(mix(k.well, k.deep, lit))
                .flex()
                .items_center()
                .gap(px(16.))
                .role(gpui::Role::Button)
                .aria_label(aria)
                .child(
                    div()
                        .size(px(56.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(mix(k.hover, white().opacity(0.18), lit))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(26.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(letter),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .min_w_0()
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(label))
                        .child(num(div()).text_size(px(13.)).text_color(sub).truncate().child(format!("{}  ·  {}", fmt_lufs(lufs), fmt_tp(tp)))),
                );
            if can {
                el.cursor_pointer().hover(|s| s.opacity(0.92)).on_click(move |_, w, cx| act(w, cx))
            } else {
                el.opacity(0.55)
            }
        };
        let lit_a = if aud.active { 1. - pick } else { 0. };
        let lit_b = if aud.active { pick } else { 0. };
        let tile_a = branch_tile(
            format!("{}-aud-a", self.id),
            "A",
            crate::l(locale, "原始直通", "Raw bypass"),
            crate::l(locale, "A · 原始直通", "A · Raw Bypass"),
            lit_a,
            aud.branch_a_lufs,
            aud.branch_a_true_peak_db,
            Rc::new(send(&a.on_switch_audition_branch, AuditionBranchView::RawA)),
        );
        let tile_b = branch_tile(
            format!("{}-aud-b", self.id),
            "B",
            crate::l(locale, "处理链", "Processed"),
            crate::l(locale, "B · 处理链", "B · Processed"),
            lit_b,
            aud.branch_b_lufs,
            aud.branch_b_true_peak_db,
            Rc::new(send(&a.on_switch_audition_branch, AuditionBranchView::ProcessedB)),
        );
        let offset = div()
            .size(px(92.))
            .flex_shrink_0()
            .rounded_full()
            .bg(k.card)
            .border_2()
            .border_color(k.tone)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(num(div()).text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(format!("{:+.2}", aud.compensation_gain_db)))
            .child(div().text_size(px(11.5)).text_color(k.muted).child(if en { "dB offset" } else { "dB 补偿" }));
        let status = if en && aud.status_label == "未启用等响度对比" { "Equal-loudness comparison off".to_string() } else { aud.status_label.clone() };
        let (start_s, dur_s) = (aud.start_seconds, aud.duration_seconds);
        let pick_of = |v: f64, opts: [f64; 2]| opts.iter().position(|o| (v - o).abs() < 0.1);
        let seg = |id: String, label: &'static str, op: DspAuditionOp| Seg { id, label: label.into(), act: Rc::new(send(&a.on_audition_op, op)) };
        let starts = segmented(
            k,
            f,
            format!("{}-nova-aud-start", self.id),
            vec![
                seg(format!("{}-aud-s0", self.id), "0s", DspAuditionOp::SetStartSeconds(0.0)),
                seg(format!("{}-aud-s30", self.id), "30s", DspAuditionOp::SetStartSeconds(30.0)),
            ],
            pick_of(start_s, [0., 30.]),
            w,
            cx,
        );
        let windows = segmented(
            k,
            f,
            format!("{}-nova-aud-dur", self.id),
            vec![
                seg(format!("{}-aud-d10", self.id), "10s", DspAuditionOp::SetDurationSeconds(10.0)),
                seg(format!("{}-aud-d15", self.id), "15s", DspAuditionOp::SetDurationSeconds(15.0)),
            ],
            pick_of(dur_s, [10., 15.]),
            w,
            cx,
        );
        let readout = if en {
            format!(
                "A: {} ({}) | B: {} ({}) | Offset {:+.2} dB",
                fmt_lufs(aud.branch_a_lufs),
                fmt_tp(aud.branch_a_true_peak_db),
                fmt_lufs(aud.branch_b_lufs),
                fmt_tp(aud.branch_b_true_peak_db),
                aud.compensation_gain_db
            )
        } else {
            format!(
                "A: {} ({}) | B: {} ({}) | 补偿 {:+.2} dB",
                fmt_lufs(aud.branch_a_lufs),
                fmt_tp(aud.branch_a_true_peak_db),
                fmt_lufs(aud.branch_b_lufs),
                fmt_tp(aud.branch_b_true_peak_db),
                aud.compensation_gain_db
            )
        };
        let labelled = |label: &'static str, control: Div| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().text_size(px(13.)).text_color(k.muted).whitespace_nowrap().child(label))
                .child(div().w(px(132.)).child(control))
        };
        card(k)
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.))
                            .child(heading(k, crate::l(locale, "等响度 A/B 盲听对比", "Equal-Loudness A/B"), None))
                            .child(chip(k, status, Some(if aud.active { k.green } else { k.faint }))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Pill::new(k, format!("{}-aud-measure", self.id), crate::l(locale, "测量并匹配响度", "Measure & match"))
                                    .glyph(Glyph::Gauge)
                                    .look(Look::Solid)
                                    .disabled(aud.busy || aud.unsupported_reason.is_some())
                                    .on_click(send(&a.on_audition_op, DspAuditionOp::MeasureAndMatch)),
                            )
                            .when(aud.active, |d| {
                                d.child(
                                    Pill::new(k, format!("{}-aud-exit", self.id), crate::l(locale, "退出对比", "Exit A/B"))
                                        .glyph(Glyph::Close)
                                        .on_click(send(&a.on_toggle_audition, false)),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.))
                    .child(rise(tile_a, f.out(0.06, 0.6), f.travel(10.)).flex_1().min_w(px(200.)))
                    .child(rise(offset, f.pop(0.14, 0.6).min(1.), 0.))
                    .child(rise(tile_b, f.out(0.1, 0.6), f.travel(10.)).flex_1().min_w(px(200.))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(18.))
                    .child(num(div()).font_family(crate::nova::hei()).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(k.ink).child(if en {
                        format!("Start {start_s:.0}s · Window {dur_s:.0}s")
                    } else {
                        format!("起点 {start_s:.0}s · 窗口 {dur_s:.0}s")
                    }))
                    .child(labelled(crate::l(locale, "起点", "Start"), starts))
                    .child(labelled(crate::l(locale, "窗口", "Window"), windows)),
            )
            .child(num(div()).text_size(px(12.5)).text_color(k.muted).child(readout))
            .when_some(aud.unsupported_reason.clone(), |d, reason| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(k.amber)
                        .child(div().size(px(7.)).rounded_full().bg(k.amber))
                        .child(if en { format!("Unavailable: {reason}") } else { format!("不可对比：{reason}") }),
                )
            })
    }

    /// Scenes as tiles, with the manager's duplicate and enable switches.
    fn nova_scenes(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let a = &self.actions;
        let open_mgr = m.open_dropdown.as_deref() == Some("scene-mgr");
        let selected_scene = m.scenes.iter().find(|s| s.id == m.selected_scene_id);
        let sid = selected_scene.map(|s| s.id.clone()).unwrap_or_default();
        let sc_en = selected_scene.is_some_and(|s| s.enabled);
        let can_quick_del = m.scenes.len() > 1 && !sid.is_empty();

        let mut tiles = div().flex().flex_wrap().gap(px(12.));
        for (i, sc) in m.scenes.iter().enumerate() {
            let selected = sc.id == m.selected_scene_id;
            let is_pinned = sc.pinned || m.pinned_scene_id.as_deref() == Some(sc.id.as_str());
            let dot = if !sc.enabled {
                k.faint
            } else if is_pinned {
                k.blue
            } else {
                k.green
            };
            let status = if !sc.enabled {
                crate::l(locale, "已禁用", "Disabled")
            } else if is_pinned {
                crate::l(locale, "已固定", "Pinned")
            } else if selected && m.dirty {
                crate::l(locale, "未保存更改", "Unsaved changes")
            } else if selected && m.ack_revision.is_some() {
                crate::l(locale, "已应用", "Applied")
            } else {
                crate::l(locale, "待命", "Standby")
            };
            let name = if locale.is_en() && sc.name == "默认桌面声学场景" { "Default Acoustic Scene".to_string() } else { sc.name.clone() };
            let s = glide(format!("{}-nova-sc-{}", self.id, sc.id), if selected { 1. } else { 0. }, 0.35, f, w, cx);
            let (hs, hv) = hover(format!("{}-nova-sch-{}", self.id, sc.id), f, w, cx);
            let fg = mix(k.ink, white(), s);
            let sub = mix(k.muted, white().opacity(0.78), s);
            let scene_id = sc.id.clone();
            let on_sel = a.on_select_scene.clone();
            let tile = div()
                .id(key(format!("{}-sc-{}", self.id, sc.id)))
                .relative()
                .top(px(-2. * hv * (1. - s)))
                .w(px(208.))
                .p(px(16.))
                .rounded(crate::nova::rad(22.))
                .bg(mix(mix(k.card, k.well, if k.dark { 0. } else { 0.4 * hv }), k.deep, s))
                .when(!k.dark, |d| d.shadow(lift(false)))
                .flex()
                .flex_col()
                .gap(px(10.))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(name.clone()))
                .on_hover(track_hover(&hs))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    if let Some(cb) = &on_sel {
                        cb(scene_id.clone(), w, cx);
                    }
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(div().size(px(8.)).rounded_full().bg(if selected { white() } else { dot }))
                                .child(div().text_size(px(12.5)).text_color(sub).child(status)),
                        )
                        .when(is_pinned, |d| d.child(glyph(Glyph::Pin, 14., if selected { white() } else { k.blue }))),
                )
                .child(div().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(name))
                .child(num(div()).font_family(crate::nova::hei()).text_size(px(12.5)).text_color(sub).child(if locale.is_en() {
                    format!("Priority {}", sc.priority)
                } else {
                    format!("优先级 {}", sc.priority)
                }));
            tiles = tiles.child(rise(tile, f.out(0.26 + i as f32 * 0.04, 0.7), f.travel(10.)));
        }
        let add_id = format!("{}-sc-add", self.id);
        let add_audit = add_id.clone();
        let on_create = a.on_scene_op.clone();
        tiles = tiles.child(
            div()
                .on_children_prepainted(move |b, _, cx| {
                    crate::audit::record(add_audit.clone(), b.clone(), cx);
                    crate::audit::record("dsp-scene-add".into(), b, cx);
                })
                .id(key(add_id))
                .w(px(132.))
                .min_h(px(104.))
                .rounded(crate::nova::rad(22.))
                .bg(k.well)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(k.hover))
                .active(|s| s.opacity(0.8))
                .role(gpui::Role::Button)
                .aria_label(crate::l(locale, "新建场景", "New scene"))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    if let Some(cb) = &on_create {
                        cb(DspSceneOp::Create, w, cx);
                    }
                })
                .child(div().size(px(36.)).rounded_full().bg(k.tone).flex().items_center().justify_center().child(glyph(Glyph::Plus, 15., k.hue)))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(k.ink).child(crate::l(locale, "新建场景", "New scene"))),
        );

        let mgr_f = reveal(format!("{}-nova-scmgr", self.id), open_mgr, f, w, cx);
        card(k)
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
                            .flex_1()
                            .min_w(px(260.))
                            .child(heading(k, crate::l(locale, "场景", "Scenes"), Some(m.scenes.len().to_string())))
                            .child(caption(
                                k,
                                crate::l(
                                    locale,
                                    "引擎按优先级自动选择匹配当前设备与格式的场景，也可以固定使用其中一个。",
                                    "The engine picks the highest-priority scene matching your device and format, or you can pin one.",
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Pill::new(k, format!("{}-sc-mgr-btn", self.id), crate::l(locale, "场景管理", "Manage scenes"))
                                    .trail(if open_mgr { Glyph::ChevronUp } else { Glyph::ChevronDown })
                                    .lit(open_mgr)
                                    .on_press(send(&a.on_toggle_dropdown, (!open_mgr).then(|| "scene-mgr".to_string()))),
                            )
                            .child(
                                Pill::new(k, format!("{}-scene-delete", self.id), crate::l(locale, "删除", "Delete"))
                                    .glyph(Glyph::Trash)
                                    .look(Look::Danger)
                                    .disabled(!can_quick_del)
                                    .on_click(send(&a.on_scene_op, DspSceneOp::Delete(sid.clone()))),
                            ),
                    ),
            )
            .when(open_mgr, |d| {
                d.child(rise(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .p(px(8.))
                        .rounded(crate::nova::rad(22.))
                        .bg(k.tone)
                        .child(
                            Pill::new(k, format!("{}-sc-dup", self.id), crate::l(locale, "复制当前场景", "Duplicate scene"))
                                .glyph(Glyph::Stack)
                                .disabled(sid.is_empty())
                                .on_click(send(&a.on_scene_op, DspSceneOp::Duplicate(sid.clone()))),
                        )
                        .child(
                            Pill::new(
                                k,
                                format!("{}-sc-tog", self.id),
                                if sc_en { crate::l(locale, "禁用此场景", "Disable scene") } else { crate::l(locale, "启用此场景", "Enable scene") },
                            )
                            .glyph(Glyph::Power)
                            .disabled(sid.is_empty())
                            .on_click(send(&a.on_scene_op, DspSceneOp::ToggleEnabled(sid.clone(), !sc_en))),
                        ),
                    mgr_f.out(0., 0.5),
                    mgr_f.travel(8.),
                ))
            })
            .child(tiles)
    }

    /// The chain as a line of stations from the input to the output; rows drag to reorder.
    #[allow(clippy::too_many_arguments)]
    fn nova_chain(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Stateful<Div> {
        let m = &self.model;
        let a = &self.actions;
        let en = locale.is_en();
        let drag_entity = w.use_keyed_state(ElementId::Name(SharedString::from(format!("{}-rack-drag", self.id))), cx, |_, _| RackDragState::default());
        let drag_src = drag_entity.read(cx).source_idx.clone();
        let processing_count = m.nodes.iter().filter(|n| n.active).count();
        let quiet = m.direct_mode || !m.dsp_enabled;
        let move_to = |from: usize, to: usize| {
            let cb = a.on_move_node.clone();
            move |w: &mut Window, cx: &mut App| {
                if let Some(cb) = &cb {
                    cb(from, to, w, cx);
                }
            }
        };

        // A row's left column: a piece of the line and the station on it.
        let rail = |station: Div, top: bool, bottom: bool| {
            div()
                .relative()
                .w(px(36.))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .when(top, |d| d.child(div().absolute().top_0().h(gpui::relative(0.5)).left(px(17.)).w(px(2.)).bg(k.line)))
                .when(bottom, |d| d.child(div().absolute().bottom_0().h(gpui::relative(0.5)).left(px(17.)).w(px(2.)).bg(k.line)))
                .child(station)
        };
        let terminal = |station: Div, title: &'static str, sub: String, top: bool, bottom: bool| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(54.))
                .child(rail(station, top, bottom))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(title))
                        .child(div().text_size(px(12.5)).text_color(k.muted).child(sub)),
                )
        };

        let mut rows = div().flex().flex_col().child(terminal(
            div().size(px(16.)).rounded_full().border_2().border_color(k.ink).bg(k.card),
            crate::l(locale, "输入", "Input"),
            crate::l(locale, "场景与自动匹配", "Scene & auto-match").into(),
            false,
            true,
        ));
        let count = m.nodes.len();
        for (idx, node) in m.nodes.iter().enumerate() {
            let selected = m.selected_node_id.as_deref() == Some(node.id.as_str());
            let processing = !m.dirty && !(quiet || node.bypassed || !node.enabled || !node.active);
            let state = if m.dirty {
                crate::l(locale, "待保存", "Pending")
            } else if !processing {
                crate::l(locale, "已旁路", "Bypassed")
            } else {
                crate::l(locale, "处理中", "Active")
            };
            let station = if processing {
                div()
                    .size(px(24.))
                    .rounded_full()
                    .bg(k.tone)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(12.)).rounded_full().bg(k.hue))
            } else if node.enabled {
                div().size(px(14.)).rounded_full().border_2().border_color(k.hue).bg(k.card)
            } else {
                div().size(px(12.)).rounded_full().border_2().border_color(k.faint).bg(k.card)
            };
            let kp = f.out(0.34 + idx as f32 * 0.05, 0.6);
            let group = SharedString::from(format!("{}-nova-node-{idx}", self.id));
            let (src_down, src_up) = (drag_src.clone(), drag_src.clone());
            let on_drop_move = a.on_move_node.clone();
            let on_sel = a.on_select_node.clone();
            let node_id = node.id.clone();
            let actions = div()
                .id(key(format!("{}-actions-{idx}", self.id)))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(2.))
                .when(!selected, |d| d.opacity(0.42).group_hover(group.clone(), |s| s.opacity(1.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    Pill::icon(k, format!("{}-up-{idx}", self.id), Glyph::Up)
                        .audit(format!("rack-up-{idx}"))
                        .look(Look::Quiet)
                        .small()
                        .disabled(idx == 0)
                        .on_press(move_to(idx, idx.saturating_sub(1))),
                )
                .child(
                    Pill::icon(k, format!("{}-dn-{idx}", self.id), Glyph::Down)
                        .audit(format!("rack-down-{idx}"))
                        .look(Look::Quiet)
                        .small()
                        .disabled(idx + 1 >= count)
                        .on_press(move_to(idx, idx + 1)),
                )
                .child(
                    Pill::icon(k, format!("{}-ntog-{idx}", self.id), Glyph::Power)
                        .audit(format!("rack-toggle-{idx}"))
                        .look(if node.enabled && !m.direct_mode { Look::Lit } else { Look::Quiet })
                        .small()
                        .on_press({
                            let (cb, nid, next) = (a.on_toggle_node.clone(), node.id.clone(), !node.enabled);
                            move |w, cx| {
                                if let Some(cb) = &cb {
                                    cb(nid.clone(), next, w, cx);
                                }
                            }
                        }),
                )
                .child(
                    Pill::icon(k, format!("{}-del-{idx}", self.id), Glyph::Trash)
                        .audit(format!("rack-remove-{idx}"))
                        .look(Look::Quiet)
                        .small()
                        .on_press(send(&a.on_remove_node, node.id.clone())),
                );
            let row = div()
                .id(key(format!("{}-node-{idx}", self.id)))
                .group(group)
                .flex()
                .items_center()
                .gap(px(10.))
                .pr(px(8.))
                .h(px(60.))
                .rounded(crate::nova::rad(18.))
                .when(selected, |d| d.bg(k.tone))
                .when(!selected, |d| d.hover(|s| s.bg(k.well)))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    *src_down.lock() = Some(idx);
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    let from = src_up.lock().take();
                    if let Some(from_idx) = from
                        && from_idx != idx
                        && let Some(cb) = &on_drop_move
                    {
                        cb(from_idx, idx, w, cx);
                    }
                })
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &on_sel {
                        cb(node_id.clone(), w, cx);
                    }
                })
                .child(rail(station, true, true))
                .child(num(div()).w(px(22.)).flex_shrink_0().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(k.faint).child(format!("{:02}", idx + 1)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                .text_color(if selected { k.hue } else { k.ink })
                                .truncate()
                                .child(node.kind.localized_label(locale)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(div().text_size(px(12.)).text_color(if processing { k.green } else { k.muted }).child(state))
                                .when(node.kind == DspNodeKind::Vst3Plugin && node.vst3_editor_open, |d| {
                                    d.child(crate::workspaces::badge_pill(crate::l(locale, "界面已打开", "UI open"), pal.primary, pal.primary_soft))
                                }),
                        ),
                )
                .child(actions);
            rows = rows.child(rise(row, kp, f.travel(8.)));
        }
        let rate = self
            .model
            .output_stage
            .actual_sample_rate_hz
            .filter(|hz| *hz > 0)
            .map(|hz| format!("{} kHz", hz as f64 / 1000.))
            .unwrap_or_else(|| "—".into());
        rows = rows.child(terminal(
            div().size(px(16.)).rounded_full().bg(k.deep),
            crate::l(locale, "输出", "Output"),
            rate,
            true,
            false,
        ));

        let choices = DSP_NODE_CATALOG
            .iter()
            .filter(|e| !e.singleton || !m.nodes.iter().any(|n| n.kind == e.kind))
            .map(|e| SelectOption::new(e.id, e.kind.localized_label(locale)))
            .collect::<Vec<_>>();
        let on_add = a.on_add_node.clone();
        let on_open = a.on_toggle_dropdown.clone();
        let drag_clear = drag_src.clone();
        div()
            .id(key(format!("{}-chain-col", self.id)))
            .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                *drag_clear.lock() = None;
            })
            .child(
                card(k)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(heading(k, crate::l(locale, "信号链", "Signal Chain"), None))
                            .child(caption(
                                k,
                                if en {
                                    format!("{count} nodes · {processing_count} active")
                                } else {
                                    format!("{count} 个节点 · {processing_count} 个处理中")
                                },
                            )),
                    )
                    .child(rows)
                    .child(
                        BohrSelect::new("rack-add", crate::l(locale, "＋ 添加处理器", "+ Add processor"), choices)
                            .open(m.open_dropdown.as_deref() == Some("rack-add"))
                            .on_toggle(move |open, w, cx| {
                                if let Some(cb) = &on_open {
                                    cb(open.then(|| "rack-add".into()), w, cx)
                                }
                            })
                            .on_select(move |id, w, cx| {
                                if let Some(kind) = DSP_NODE_CATALOG.iter().find(|c| c.id == id.as_ref()).map(|c| c.kind)
                                    && let Some(cb) = &on_add
                                {
                                    cb(kind, w, cx)
                                }
                            }),
                    )
                    .child(
                        Pill::new(k, format!("{}-rack-vst3-scan", self.id), crate::l(locale, "扫描 VST3 插件", "Scan VST3 plugins"))
                            .glyph(Glyph::Plug)
                            .grow()
                            .on_click(fire(&a.on_scan_vst3)),
                    ),
            )
    }

    /// The selected scene's header and pin switches above the classic node inspector.
    fn nova_inspector(&self, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale) -> Div {
        let m = &self.model;
        let a = &self.actions;
        let en = locale.is_en();
        let current = m.scenes.iter().find(|s| s.id == m.selected_scene_id);
        let name = current
            .map(|s| if en && s.name == "默认桌面声学场景" { "Default Acoustic Scene".to_string() } else { s.name.clone() })
            .unwrap_or_else(|| crate::l(locale, "当前效果链", "Current chain").to_string());
        let pinned = current.is_some_and(|s| s.pinned || m.pinned_scene_id.as_deref() == Some(s.id.as_str()));
        let rules = current
            .map(|s| {
                let mut parts = Vec::new();
                if let Some(d) = &s.rules.device_match {
                    parts.push(if en { format!("Device:{d}") } else { format!("设备:{d}") });
                }
                if let Some(b) = &s.rules.backend_match {
                    parts.push(if en { format!("Backend:{b}") } else { format!("后端:{b}") });
                }
                if let Some(l) = &s.rules.layout_match {
                    parts.push(if en { format!("Layout:{l}") } else { format!("声道:{l}") });
                }
                if let Some(kind) = &s.rules.source_kind {
                    parts.push(if en { format!("Format:{kind}") } else { format!("格式:{kind}") });
                }
                if s.rules.min_sample_rate_hz.is_some() || s.rules.max_sample_rate_hz.is_some() {
                    parts.push(format!(
                        "{}:{}-{}",
                        crate::l(locale, "采样率", "Rate"),
                        s.rules.min_sample_rate_hz.map(|v| format!("{v}Hz")).unwrap_or_else(|| "0".into()),
                        s.rules.max_sample_rate_hz.map(|v| format!("{v}Hz")).unwrap_or_else(|| "∞".into()),
                    ));
                }
                if parts.is_empty() { crate::l(locale, "任意设备与格式", "Any device & format").to_string() } else { parts.join(" · ") }
            })
            .unwrap_or_else(|| crate::l(locale, "任意设备与格式", "Any device & format").to_string());
        let state = if m.dirty {
            crate::l(locale, "待保存", "Pending")
        } else if m.ack_revision.is_some() {
            crate::l(locale, "已应用", "Applied")
        } else {
            crate::l(locale, "待命", "Standby")
        };
        let priority = current
            .map(|s| if en { format!("Priority {}", s.priority) } else { format!("优先级 {}", s.priority) })
            .unwrap_or_else(|| crate::l(locale, "无固定场景", "No pinned scene").to_string());
        card(k)
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .min_w(px(220.))
                            .flex_1()
                            .child(div().text_size(px(crate::nova::title(22.))).line_height(px(crate::nova::title(28.))).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).truncate().child(name))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(chip(k, state, Some(if m.dirty { k.amber } else { k.green })))
                                    .child(chip(k, priority, None))
                                    .child(div().text_size(px(12.5)).text_color(k.faint).child(crate::l(locale, "保存后会重新应用", "Re-applies on save"))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(glyph(Glyph::Path, 14., k.hue))
                                    .child(div().text_size(px(13.)).text_color(k.muted).truncate().child(rules)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Pill::new(
                                    k,
                                    format!("{}-sc-pin", self.id),
                                    if pinned { crate::l(locale, "已固定此场景", "Pinned") } else { crate::l(locale, "固定使用此场景", "Pin scene") },
                                )
                                .glyph(Glyph::Pin)
                                .lit(pinned)
                                .on_press(send(&a.on_scene_op, DspSceneOp::Pin(Some(m.selected_scene_id.clone())))),
                            )
                            .child(
                                Pill::new(k, format!("{}-sc-unpin", self.id), crate::l(locale, "恢复自动匹配", "Restore auto-match"))
                                    .glyph(Glyph::Refresh)
                                    .look(if m.pinned_scene_id.is_some() { Look::Plain } else { Look::Quiet })
                                    .on_press(send(&a.on_scene_op, DspSceneOp::Pin(None))),
                            ),
                    ),
            )
            .child(div().h(px(1.)).w_full().bg(k.line))
            .child(self.render_selected_node_inspector(pal, locale))
    }
}
