use super::*;

impl AudioWorkspaceView {
    pub(super) fn render_dsp_rack(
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

        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_apply = self.actions.on_apply.clone();

        let drag_entity = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-rack-drag", self.id))),
            cx,
            |_, _| RackDragState::default(),
        );
        let drag_src = drag_entity.read(cx).source_idx.clone();

        // Save status toolbar (`● 已保存` | `↺ ↻ [还原] ⋯ [保存更改]`)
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
                            .child(if !model.status_message.is_empty() {
                                model.status_message.clone()
                            } else if model.dirty {
                                crate::l(locale, "未保存更改", "Unsaved changes").into()
                            } else if model.ack_revision.is_some() {
                                crate::l(locale, "已保存", "Saved").into()
                            } else {
                                crate::l(locale, "尚未读取效果链", "Chain not loaded yet").into()
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let undo_id = format!("{}-undo-btn", self.id);
                        let undo_audit = undo_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(undo_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(undo_id)))
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(if model.can_undo {
                                ink
                            } else {
                                muted.opacity(0.5)
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_undo {
                                    cb(w, a);
                                }
                            })
                            .child("↺")
                    })
                    .child({
                        let redo_id = format!("{}-redo-btn", self.id);
                        let redo_audit = redo_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(redo_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(redo_id)))
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(if model.can_redo {
                                ink
                            } else {
                                muted.opacity(0.5)
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_redo {
                                    cb(w, a);
                                }
                            })
                            .child("↻")
                    })
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                crate::audit::record("rack-revert".into(), b, cx)
                            })
                            .id("rack-revert")
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, {
                                let cb = self.actions.on_revert.clone();
                                move |_, w, cx| {
                                    if let Some(cb) = &cb {
                                        cb(w, cx)
                                    }
                                }
                            })
                            .px(px(12.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(locale, "还原", "Revert")),
                    )
                    .child({
                        let open_ab = model.audition.active
                            || model.open_dropdown.as_deref() == Some("audition-panel");
                        let on_ab_panel = self.actions.on_toggle_dropdown.clone();
                        let ab_id = format!("{}-ab-toggle-btn", self.id);
                        let ab_audit = ab_id.clone();
                        let aud_audit = format!("{}-audition-btn", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(ab_audit.clone(), b.clone(), cx);
                                crate::audit::record(aud_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(ab_id)))
                            .px(px(10.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if open_ab { rgba(0x3b82f624) } else { subtle_bg })
                            .border_1()
                            .border_color(if open_ab { rgb(0x3b82f6) } else { border_c })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .text_color(if open_ab { ink } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_ab_panel {
                                    cb((!open_ab).then(|| "audition-panel".into()), w, a);
                                }
                            })
                            .child(crate::l(locale, "A/B 对比", "A/B Audition"))
                    })
                    .child({
                        let on_exp = self.actions.on_tedsp_op.clone();
                        BohrButton::new(
                            format!("{}-tedsp-export", self.id),
                            crate::l(locale, "导出 .tedsp", "Export .tedsp"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_exp {
                                    cb(DspTedspOp::Export, w, a);
                                }
                            })
                    })
                    .child({
                        let on_imp = self.actions.on_tedsp_op.clone();
                        BohrButton::new(
                            format!("{}-tedsp-import", self.id),
                            crate::l(locale, "导入 .tedsp", "Import .tedsp"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_imp {
                                    cb(DspTedspOp::Import, w, a);
                                }
                            })
                    })
                    .child({
                        let open_more = model.open_dropdown.as_deref() == Some("rack-more");
                        let on_more = self.actions.on_toggle_dropdown.clone();
                        let more_id = format!("{}-more-btn", self.id);
                        let more_audit = more_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(more_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(more_id)))
                            .px(px(8.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if open_more { rgba(0xffffff14) } else { subtle_bg })
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_color(if open_more { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_more {
                                    cb((!open_more).then(|| "rack-more".into()), w, a);
                                }
                            })
                            .child("⋯")
                    })
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                crate::audit::record("rack-save".into(), b, cx)
                            })
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-save-btn",
                                self.id
                            ))))
                            .px(px(14.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(if model.dirty {
                                rgb(0x2563eb)
                            } else {
                                rgba(0xffffff10)
                            })
                            .border_1()
                            .border_color(if model.dirty { rgb(0x3b82f6) } else { border_c })
                            .flex()
                            .items_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if model.dirty { rgb(0xffffff) } else { muted })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_apply {
                                    cb(w, a);
                                }
                            })
                            .child(crate::l(locale, "保存更改", "Save changes")),
                    ),
            );

        // Left column: Scenes (`场景 1`)
        let mut scenes_col = div()
            .w(px(210.0))
            .flex_shrink_0()
            .p(px(16.0))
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
                            .items_baseline()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "场景", "Scenes")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(model.scenes.len().to_string()),
                            ),
                    )
                    .child({
                        let on_create_sc = self.actions.on_scene_op.clone();
                        let sc_add_id = format!("{}-sc-add", self.id);
                        let sc_add_audit = sc_add_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(sc_add_audit.clone(), b.clone(), cx);
                                crate::audit::record("dsp-scene-add".into(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(sc_add_id)))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .text_size(px(15.0))
                            .text_color(ink)
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_create_sc {
                                    cb(DspSceneOp::Create, w, a);
                                }
                            })
                            .child("+")
                    }),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(17.0))
                    .text_color(muted)
                    .child(
                        crate::l(
                            locale,
                            "引擎按优先级自动选择匹配当前设备与格式的场景，也可以固定使用其中一个。",
                            "The engine picks the highest-priority scene matching your device and format, or you can pin one.",
                        ),
                    ),
            );

        for sc in &model.scenes {
            let sid = sc.id.clone();
            let selected = sc.id == model.selected_scene_id;
            let is_pinned = sc.pinned || model.pinned_scene_id.as_deref() == Some(sc.id.as_str());
            let on_sel = self.actions.on_select_scene.clone();
            scenes_col = scenes_col.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-sc-{}",
                        self.id, sc.id
                    ))))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(9.0))
                    .bg(if selected {
                        subtle_bg
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if selected { border_c } else { rgba(0x00000000) })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(sid.clone(), w, a);
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .child(div().size(px(6.5)).rounded_full().bg(if !sc.enabled {
                                muted.opacity(0.4)
                            } else if is_pinned {
                                rgb(0x3b82f6)
                            } else {
                                rgb(0x22c55e)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if sc.enabled { ink } else { muted })
                                            .child(if locale.is_en() && sc.name == "默认桌面声学场景" {
                                                "Default Acoustic Scene".to_string()
                                            } else {
                                                sc.name.clone()
                                            }),
                                    )
                                    .child(
                                        div().text_size(px(10.5)).text_color(if !sc.enabled {
                                            muted
                                        } else if is_pinned {
                                            rgb(0x60a5fa)
                                        } else {
                                            rgb(0x4ade80)
                                        }).child(
                                            if !sc.enabled {
                                                crate::l(locale, "已禁用", "Disabled")
                                            } else if is_pinned {
                                                crate::l(locale, "已固定", "Pinned")
                                            } else if selected && model.dirty {
                                                crate::l(locale, "未保存更改", "Unsaved changes")
                                            } else if selected && model.ack_revision.is_some() {
                                                crate::l(locale, "已应用", "Applied")
                                            } else {
                                                crate::l(locale, "待命", "Standby")
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(sc.priority.to_string()),
                    ),
            );
        }
        let open_sc_mgr = model.open_dropdown.as_deref() == Some("scene-mgr");
        let on_sc_mgr = self.actions.on_toggle_dropdown.clone();
        let sc_mgr_id = format!("{}-sc-mgr-btn", self.id);
        let sc_mgr_audit = sc_mgr_id.clone();
        let sel_sc_del = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id);
        let sid_quick_del = sel_sc_del.map(|s| s.id.clone()).unwrap_or_default();
        let can_quick_del = model.scenes.len() > 1 && !sid_quick_del.is_empty();
        let on_quick_del = self.actions.on_scene_op.clone();
        scenes_col = scenes_col
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .mt(px(4.0))
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(sc_mgr_audit.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(sc_mgr_id)))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(if open_sc_mgr { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_sc_mgr {
                                    cb((!open_sc_mgr).then(|| "scene-mgr".into()), w, a);
                                }
                            })
                            .child(if open_sc_mgr {
                                crate::l(locale, "场景管理  ⌃", "Manage scenes  ⌃")
                            } else {
                                crate::l(locale, "场景管理  ⌄", "Manage scenes  ⌄")
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-scene-delete", self.id),
                            crate::l(locale, "删除", "Delete"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .disabled(!can_quick_del)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_quick_del {
                                    cb(DspSceneOp::Delete(sid_quick_del.clone()), w, a);
                                }
                            }),
                    ),
            )
            .when(open_sc_mgr, |col| {
                let sel_sc = model
                    .scenes
                    .iter()
                    .find(|s| s.id == model.selected_scene_id);
                let sid = sel_sc.map(|s| s.id.clone()).unwrap_or_default();
                let sc_en = sel_sc.is_some_and(|s| s.enabled);
                let on_dup = self.actions.on_scene_op.clone();
                let on_en = self.actions.on_scene_op.clone();
                let sid_dup = sid.clone();
                let sid_en = sid.clone();
                col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border_c)
                        .child(
                            BohrButton::new(
                                format!("{}-sc-dup", self.id),
                                crate::l(locale, "复制当前场景", "Duplicate scene"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .disabled(sid_dup.is_empty())
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_dup {
                                        cb(DspSceneOp::Duplicate(sid_dup.clone()), w, a);
                                    }
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-sc-tog", self.id),
                                if sc_en {
                                    crate::l(locale, "禁用此场景", "Disable scene")
                                } else {
                                    crate::l(locale, "启用此场景", "Enable scene")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(sid_en.is_empty())
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_en {
                                    cb(DspSceneOp::ToggleEnabled(sid_en.clone(), !sc_en), w, a);
                                }
                            }),
                        ),
                )
            });

        // Middle column: Signal Chain timeline (`信号链` + `01..N` zero-overlap rows!)
        let active_processing = model.nodes.iter().filter(|n| n.active).count();
        let drag_clear = drag_src.clone();
        let mut chain_col = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-chain-col",
                self.id
            ))))
            .w(px(292.0))
            .flex_shrink_0()
            .p(px(16.0))
            .border_r_1()
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                *drag_clear.lock() = None;
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::l(locale, "信号链", "Signal Chain")),
                    )
                    .child(div().text_size(px(11.0)).text_color(muted).child(if locale.is_en() {
                        format!(
                            "{} nodes · {} active",
                            model.nodes.len(),
                            active_processing
                        )
                    } else {
                        format!(
                            "{} 个节点 · {} 个处理中",
                            model.nodes.len(),
                            active_processing
                        )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded_full()
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("→"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "输入", "Input")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(crate::l(locale, "场景与自动匹配", "Scene & auto-match")),
                            ),
                    ),
            );

        let mut chain_nodes_wrap = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            // Continuous vertical signal-chain rail running through every node status dot
            .child(
                div()
                    .absolute()
                    .left(px(13.0))
                    .top(px(6.0))
                    .bottom(px(18.0))
                    .w(px(1.0))
                    .bg(if dark {
                        rgba(0xffffff18)
                    } else {
                        rgba(0x0f172a18)
                    }),
            );

        let node_count = model.nodes.len();
        for (idx, node) in model.nodes.iter().enumerate() {
            let selected = model.selected_node_id.as_deref() == Some(node.id.as_str());
            let node_id = node.id.clone();
            let node_id_tog = node.id.clone();
            let node_id_del = node.id.clone();
            let next_enabled = !node.enabled;
            let on_sel = self.actions.on_select_node.clone();
            let on_tog = self.actions.on_toggle_node.clone();
            let on_move_up = self.actions.on_move_node.clone();
            let on_move_down = self.actions.on_move_node.clone();
            let on_drop_move = self.actions.on_move_node.clone();
            let on_del = self.actions.on_remove_node.clone();
            let src_down = drag_src.clone();
            let src_up = drag_src.clone();

            let node_processing = !model.dirty
                && !(model.direct_mode
                    || !model.dsp_enabled
                    || node.bypassed
                    || !node.enabled
                    || !node.active);
            let state_text = if model.dirty {
                crate::l(locale, "待保存", "Pending")
            } else if !node_processing {
                crate::l(locale, "已旁路", "Bypassed")
            } else {
                crate::l(locale, "处理中", "Active")
            };

            let row = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-node-{idx}",
                    self.id
                ))))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(if selected {
                    rgba(0xffffff0a)
                } else {
                    rgba(0x00000000)
                })
                .border_1()
                .border_color(if selected {
                    rgba(0xffffff24)
                } else {
                    rgba(0x00000000)
                })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    *src_down.lock() = Some(idx);
                })
                .on_mouse_up(MouseButton::Left, move |_, w, a| {
                    let from = src_up.lock().take();
                    if let Some(from_idx) = from {
                        if from_idx != idx {
                            if let Some(cb) = &on_drop_move {
                                cb(from_idx, idx, w, a);
                            }
                        }
                    }
                })
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_sel {
                        cb(node_id.clone(), w, a);
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if node_processing {
                                    rgb(0x22c55e)
                                } else {
                                    muted.opacity(0.6)
                                })
                                .bg(if node_processing {
                                    rgb(0x22c55e)
                                } else {
                                    rgba(0x00000000)
                                }),
                        )
                        .child(
                            div()
                                .w(px(20.0))
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("{:02}", idx + 1)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(if selected {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(ink)
                                        .text_ellipsis()
                                        .child(node.kind.localized_label(locale)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(if node_processing {
                                                    rgb(0x4ade80)
                                                } else {
                                                    muted
                                                })
                                                .child(state_text),
                                        )
                                        .when(
                                            node.kind == DspNodeKind::Vst3Plugin && node.vst3_editor_open,
                                            |el| {
                                                el.child(crate::workspaces::badge_pill(
                                                    crate::l(locale, "界面已打开", "UI open"),
                                                    pal.primary,
                                                    pal.primary_soft,
                                                ))
                                            },
                                        ),
                                ),
                        ),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{}-actions-{idx}",
                            self.id
                        ))))
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-up-{idx}"), b, cx)
                                })
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-up-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if idx > 0 {
                                        if let Some(cb) = &on_move_up {
                                            cb(idx, idx - 1, w, a);
                                        }
                                    }
                                })
                                .child("↑"),
                        )
                        .child(
                            div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-down-{idx}"), b, cx)
                                })
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-dn-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if idx + 1 < node_count {
                                        if let Some(cb) = &on_move_down {
                                            cb(idx, idx + 1, w, a);
                                        }
                                    }
                                })
                                .child("↓"),
                        )
                        .child(
                            div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-toggle-{idx}"), b, cx)
                                })
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-ntog-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .text_color(if node.enabled && !model.direct_mode {
                                    rgb(0x60a5fa)
                                } else {
                                    muted
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_tog {
                                        cb(node_id_tog.clone(), next_enabled, w, a);
                                    }
                                })
                                .child("⏻"),
                        )
                        .child(
                            div()
                                .on_children_prepainted(move |b, _, cx| {
                                    crate::audit::record(format!("rack-remove-{idx}"), b, cx)
                                })
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-del-{idx}",
                                    self.id
                                ))))
                                .px(px(2.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &on_del {
                                        cb(node_id_del.clone(), w, a);
                                    }
                                })
                                .child("×"),
                        ),
                );
            chain_nodes_wrap = chain_nodes_wrap.child(row);
        }
        let choices = DSP_NODE_CATALOG
            .iter()
            .filter(|e| !e.singleton || !model.nodes.iter().any(|n| n.kind == e.kind))
            .map(|e| SelectOption::new(e.id, e.kind.localized_label(locale)))
            .collect::<Vec<_>>();
        let on_add = self.actions.on_add_node.clone();
        let on_open = self.actions.on_toggle_dropdown.clone();
        let on_rack_scan_vst3 = self.actions.on_scan_vst3.clone();
        chain_col = chain_col
            .child(chain_nodes_wrap)
            .child(
                BohrSelect::new(
                    "rack-add",
                    crate::l(locale, "＋ 添加处理器", "+ Add processor"),
                    choices,
                )
                    .open(model.open_dropdown.as_deref() == Some("rack-add"))
                    .on_toggle(move |open, w, cx| {
                        if let Some(cb) = &on_open {
                            cb(open.then(|| "rack-add".into()), w, cx)
                        }
                    })
                    .on_select(move |id, w, cx| {
                        if let Some(kind) = DSP_NODE_CATALOG
                            .iter()
                            .find(|c| c.id == id.as_ref())
                            .map(|c| c.kind)
                            && let Some(cb) = &on_add
                        {
                            cb(kind, w, cx)
                        }
                    }),
            )
            .child(
                BohrButton::new(
                    format!("{}-rack-vst3-scan", self.id),
                    crate::l(locale, "扫描 VST3 插件", "Scan VST3 plugins"),
                )
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_rack_scan_vst3 {
                            cb(w, a);
                        }
                    }),
            );

        let current_scene = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id);
        let current_scene_name = current_scene
            .map(|s| {
                if locale.is_en() && s.name == "默认桌面声学场景" {
                    "Default Acoustic Scene".to_string()
                } else {
                    s.name.clone()
                }
            })
            .unwrap_or_else(|| crate::l(locale, "当前效果链", "Current chain").to_string());
        let is_current_pinned = current_scene.is_some_and(|s| {
            s.pinned || model.pinned_scene_id.as_deref() == Some(s.id.as_str())
        });
        let rule_summary_text = current_scene
            .map(|s| {
                let mut parts = Vec::new();
                if let Some(d) = &s.rules.device_match {
                    parts.push(if locale.is_en() {
                        format!("Device:{d}")
                    } else {
                        format!("设备:{d}")
                    });
                }
                if let Some(b) = &s.rules.backend_match {
                    parts.push(if locale.is_en() {
                        format!("Backend:{b}")
                    } else {
                        format!("后端:{b}")
                    });
                }
                if let Some(l) = &s.rules.layout_match {
                    parts.push(if locale.is_en() {
                        format!("Layout:{l}")
                    } else {
                        format!("声道:{l}")
                    });
                }
                if let Some(k) = &s.rules.source_kind {
                    parts.push(if locale.is_en() {
                        format!("Format:{k}")
                    } else {
                        format!("格式:{k}")
                    });
                }
                if s.rules.min_sample_rate_hz.is_some() || s.rules.max_sample_rate_hz.is_some() {
                    parts.push(format!(
                        "{}:{}-{}",
                        crate::l(locale, "采样率", "Rate"),
                        s.rules
                            .min_sample_rate_hz
                            .map(|v| format!("{v}Hz"))
                            .unwrap_or_else(|| "0".into()),
                        s.rules
                            .max_sample_rate_hz
                            .map(|v| format!("{v}Hz"))
                            .unwrap_or_else(|| "∞".into()),
                    ));
                }
                if parts.is_empty() {
                    crate::l(locale, "任意设备与格式", "Any device & format").to_string()
                } else {
                    parts.join(" · ")
                }
            })
            .unwrap_or_else(|| crate::l(locale, "任意设备与格式", "Any device & format").to_string());

        let on_pin_scene = self.actions.on_scene_op.clone();
        let on_unpin_scene = self.actions.on_scene_op.clone();
        let pin_sid = model.selected_scene_id.clone();

        let right_workspace = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            // Scene top metadata bar (`Default ● 正在播放 | 优先级 0 | 保存后会重新应用 [rules]` + `[固定使用此场景] [恢复自动匹配]`)
            .child(
                div()
                    .px(px(20.0))
                    .py(px(14.0))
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
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(current_scene_name),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .text_color(rgb(0x4ade80))
                                    .child(div().size(px(5.5)).rounded_full().bg(rgb(0x22c55e)))
                                    .child(if model.dirty {
                                        crate::l(locale, "待保存", "Pending")
                                    } else if model.ack_revision.is_some() {
                                        crate::l(locale, "已应用", "Applied")
                                    } else {
                                        crate::l(locale, "待命", "Standby")
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted.opacity(0.4))
                                    .child("|"),
                            )
                            .child(
                                div().text_size(px(11.0)).text_color(muted).child(
                                    current_scene
                                        .map(|s| {
                                            if locale.is_en() {
                                                format!("Priority {}", s.priority)
                                            } else {
                                                format!("优先级 {}", s.priority)
                                            }
                                        })
                                        .unwrap_or_else(|| {
                                            crate::l(locale, "无固定场景", "No pinned scene")
                                                .to_string()
                                        }),
                                ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted.opacity(0.4))
                                    .child("|"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "保存后会重新应用",
                                        "Re-applies on save",
                                    )),
                            )
                            .child(
                                div()
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(rule_summary_text),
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
                                        "{}-sc-pin",
                                        self.id
                                    ))))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(if is_current_pinned {
                                        rgba(0x3b82f624)
                                    } else {
                                        subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if is_current_pinned {
                                        rgb(0x3b82f6)
                                    } else {
                                        border_c
                                    })
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(ink)
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_pin_scene {
                                            cb(DspSceneOp::Pin(Some(pin_sid.clone())), w, a);
                                        }
                                    })
                                    .child(if is_current_pinned {
                                        crate::l(locale, "⌖  已固定此场景", "⌖  Pinned")
                                    } else {
                                        crate::l(locale, "⌖  固定使用此场景", "⌖  Pin scene")
                                    }),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-sc-unpin",
                                        self.id
                                    ))))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(if model.pinned_scene_id.is_some() {
                                        ink
                                    } else {
                                        muted
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                        if let Some(cb) = &on_unpin_scene {
                                            cb(DspSceneOp::Pin(None), w, a);
                                        }
                                    })
                                    .child(crate::l(
                                        locale,
                                        "↻  恢复自动匹配",
                                        "↻  Restore auto-match",
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(chain_col)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p(px(20.0))
                            .flex()
                            .flex_col()
                            .gap(px(18.0))
                            .child(self.render_selected_node_inspector(pal, locale)),
                    ),
            );

        let show_more = model.open_dropdown.as_deref() == Some("rack-more");
        let show_audition =
            model.audition.active || model.open_dropdown.as_deref() == Some("audition-panel");

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .px(px(28.0))
            .child(save_bar)
            .when(show_more, |this| {
                let on_exp = self.actions.on_tedsp_op.clone();
                let on_imp = self.actions.on_tedsp_op.clone();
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
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(crate::l(
                                    locale,
                                    "场景包导入与导出 (.tedsp 含完整性校验)",
                                    "Scene pack import & export (.tedsp with integrity check)",
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    BohrButton::new(
                                        format!("{}-more-tedsp-export", self.id),
                                        crate::l(locale, "导出场景包 (.tedsp)", "Export pack (.tedsp)"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_exp {
                                                cb(DspTedspOp::Export, w, a);
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("{}-more-tedsp-import", self.id),
                                        crate::l(locale, "导入场景包 (.tedsp)", "Import pack (.tedsp)"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_imp {
                                                cb(DspTedspOp::Import, w, a);
                                            }
                                        }),
                                ),
                        ),
                )
            })
            .when(show_audition, |this| {
                let aud = &model.audition;
                let on_branch_a = self.actions.on_switch_audition_branch.clone();
                let on_branch_b = self.actions.on_switch_audition_branch.clone();
                let on_exit = self.actions.on_toggle_audition.clone();
                let on_measure = self.actions.on_audition_op.clone();
                let on_start = self.actions.on_audition_op.clone();
                let on_dur = self.actions.on_audition_op.clone();
                let branch_is_a = aud.branch == AuditionBranchView::RawA;
                let start_s = aud.start_seconds;
                let dur_s = aud.duration_seconds;
                let fmt_lufs = |v: Option<f64>| {
                    v.map(|n| format!("{n:.2} LUFS")).unwrap_or_else(|| "—".into())
                };
                let fmt_tp = |v: Option<f64>| {
                    v.map(|n| format!("{n:.2} dBTP")).unwrap_or_else(|| "—".into())
                };
                this.child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .rounded(px(9.0))
                        .bg(panel_bg)
                        .border_1()
                        .border_color(if aud.active { rgb(0x3b82f6) } else { border_c })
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
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(crate::l(
                                                    locale,
                                                    "等响度 A/B 盲听对比",
                                                    "Equal-Loudness A/B Audition",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .child(
                                                    if locale.is_en() && aud.status_label == "未启用等响度对比" {
                                                        "Equal-loudness comparison off".to_string()
                                                    } else {
                                                        aud.status_label.clone()
                                                    },
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            BohrButton::new(
                                                format!("{}-aud-measure", self.id),
                                                crate::l(locale, "测量并匹配响度", "Measure & match"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Primary)
                                                .disabled(aud.busy || aud.unsupported_reason.is_some())
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_measure {
                                                        cb(DspAuditionOp::MeasureAndMatch, w, a);
                                                    }
                                                }),
                                        )
                                        .child(
                                            BohrButton::new(
                                                format!("{}-aud-a", self.id),
                                                crate::l(locale, "A · 原始直通", "A · Raw Bypass"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .active(aud.active && branch_is_a)
                                                .disabled(!aud.active || aud.busy)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_branch_a {
                                                        cb(AuditionBranchView::RawA, w, a);
                                                    }
                                                }),
                                        )
                                        .child(
                                            BohrButton::new(
                                                format!("{}-aud-b", self.id),
                                                crate::l(locale, "B · 处理链", "B · Processed"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .active(aud.active && !branch_is_a)
                                                .disabled(!aud.active || aud.busy)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_branch_b {
                                                        cb(AuditionBranchView::ProcessedB, w, a);
                                                    }
                                                }),
                                        )
                                        .when(aud.active, |el| {
                                            el.child(
                                                BohrButton::new(
                                                    format!("{}-aud-exit", self.id),
                                                    crate::l(locale, "退出对比", "Exit A/B"),
                                                )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Secondary)
                                                    .on_click(move |_, w, a| {
                                                        if let Some(cb) = &on_exit {
                                                            cb(false, w, a);
                                                        }
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_wrap()
                                .gap(px(12.0))
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(if locale.is_en() {
                                    format!("Start {start_s:.0}s · Window {dur_s:.0}s")
                                } else {
                                    format!("起点 {start_s:.0}s · 窗口 {dur_s:.0}s")
                                })
                                .child(
                                    BohrButton::new(format!("{}-aud-s0", self.id), "0s")
                                        .size(BohrButtonSize::Sm)
                                        .active((start_s - 0.0).abs() < 0.1)
                                        .on_click({
                                            let cb = on_start.clone();
                                            move |_, w, a| {
                                                if let Some(cb) = &cb {
                                                    cb(DspAuditionOp::SetStartSeconds(0.0), w, a);
                                                }
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-s30", self.id), "30s")
                                        .size(BohrButtonSize::Sm)
                                        .active((start_s - 30.0).abs() < 0.1)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_start {
                                                cb(DspAuditionOp::SetStartSeconds(30.0), w, a);
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-d10", self.id), "10s")
                                        .size(BohrButtonSize::Sm)
                                        .active((dur_s - 10.0).abs() < 0.1)
                                        .on_click({
                                            let cb = on_dur.clone();
                                            move |_, w, a| {
                                                if let Some(cb) = &cb {
                                                    cb(DspAuditionOp::SetDurationSeconds(10.0), w, a);
                                                }
                                            }
                                        }),
                                )
                                .child(
                                    BohrButton::new(format!("{}-aud-d15", self.id), "15s")
                                        .size(BohrButtonSize::Sm)
                                        .active((dur_s - 15.0).abs() < 0.1)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_dur {
                                                cb(DspAuditionOp::SetDurationSeconds(15.0), w, a);
                                            }
                                        }),
                                )
                                .child(if locale.is_en() {
                                    format!(
                                        "A: {} ({}) | B: {} ({}) | Offset {:+.2} dB",
                                        fmt_lufs(aud.branch_a_lufs),
                                        fmt_tp(aud.branch_a_true_peak_db),
                                        fmt_lufs(aud.branch_b_lufs),
                                        fmt_tp(aud.branch_b_true_peak_db),
                                        aud.compensation_gain_db,
                                    )
                                } else {
                                    format!(
                                        "A: {} ({}) | B: {} ({}) | 补偿 {:+.2} dB",
                                        fmt_lufs(aud.branch_a_lufs),
                                        fmt_tp(aud.branch_a_true_peak_db),
                                        fmt_lufs(aud.branch_b_lufs),
                                        fmt_tp(aud.branch_b_true_peak_db),
                                        aud.compensation_gain_db,
                                    )
                                }),
                        )
                        .when_some(aud.unsupported_reason.clone(), |el, reason| {
                            el.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(0xf59e0b))
                                    .child(if locale.is_en() {
                                        format!("Unavailable: {reason}")
                                    } else {
                                        format!("不可对比：{reason}")
                                    }),
                            )
                        }),
                )
            })
            .child(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .child(scenes_col)
                    .child(right_workspace),
            )
    }
}
