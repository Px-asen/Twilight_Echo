use super::*;

impl AudioWorkspaceView {
    /// `资料库` tab matching Electron `47_dsp_library.png`:
    /// Save bar + binding banner + `校正资料 0` filter pills & empty card + `插件管理 0` VST3 scanner card.
    pub(super) fn render_library_tab(&self, pal: &WorkspacePalette, locale: crate::UiLocale) -> gpui::Div {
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

        let on_go_rack = self.actions.on_select_tab.clone();
        let on_scan_vst3 = self.actions.on_scan_vst3.clone();
        let on_undo = self.actions.on_undo.clone();
        let on_redo = self.actions.on_redo.clone();
        let on_revert = self.actions.on_revert.clone();
        let on_apply = self.actions.on_apply.clone();

        let current_scene_name = model
            .scenes
            .iter()
            .find(|s| s.id == model.selected_scene_id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Default".to_string());
        let selected_node = model
            .selected_node_id
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id))
            .or_else(|| model.nodes.first());
        let target_node_id = selected_node.map(|n| n.id.clone()).unwrap_or_default();
        let target_node_label = selected_node
            .map(|n| n.kind.localized_label(locale))
            .unwrap_or_else(|| crate::l(locale, "未选定节点", "No node selected"));
        let target_supports_bind = selected_node.is_some_and(|n| {
            matches!(
                n.kind,
                DspNodeKind::Equalizer | DspNodeKind::Convolver | DspNodeKind::Vst3Plugin
            )
        });

        let count_kind = |kind: &str| model.assets.iter().filter(|a| a.kind == kind).count();
        let query_lc = model.asset_query.trim().to_ascii_lowercase();
        let filtered_assets: Vec<&DspAssetSummary> = model
            .assets
            .iter()
            .filter(|a| model.asset_filter == "all" || a.kind == model.asset_filter)
            .filter(|a| {
                query_lc.is_empty()
                    || a.name.to_ascii_lowercase().contains(&query_lc)
                    || a.file_name.to_ascii_lowercase().contains(&query_lc)
            })
            .collect();

        let mut assets_panel = div().flex().flex_col().gap(px(8.0));
        if filtered_assets.is_empty() {
            assets_panel = assets_panel.child(
                div()
                    .w_full()
                    .h(px(180.0))
                    .rounded(px(10.0))
                    .bg(rgba(0xffffff03))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(ui_svg_icon(ui_svgs::INBOX, px(24.0), muted))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(if model.assets.is_empty() {
                                crate::l(locale, "资料库还是空的", "The library is empty")
                            } else {
                                crate::l(locale, "当前筛选下没有匹配的资料", "No matching assets under current filter")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "导入房间 / 耳机的脉冲响应 (IR) 或 REW、Equalizer APO、AutoEq 校正文件。",
                                "Import room/headphone impulse responses (IR) or REW, Equalizer APO, or AutoEq correction files.",
                            )),
                    ),
            );
        } else {
            for asset in &filtered_assets {
                let aid_bind = asset.id.clone();
                let aid_del = asset.id.clone();
                let nid_bind = target_node_id.clone();
                let on_bind = self.actions.on_library_op.clone();
                let on_del = self.actions.on_library_op.clone();
                let kind_lbl = match asset.kind.as_str() {
                    "convolverIr" => crate::l(locale, "脉冲响应", "Impulse Response"),
                    "correctionProfile" => crate::l(locale, "EQ 校正", "EQ Correction"),
                    "vst3Preset" => crate::l(locale, "VST3 预设", "VST3 Preset"),
                    "vst3State" => crate::l(locale, "VST3 状态", "VST3 State"),
                    other => other,
                };
                assets_panel = assets_panel.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(asset.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(muted).child(
                                    if locale.is_en() {
                                        format!(
                                            "{kind_lbl} · {} · {} KB · {} refs",
                                            asset.file_name,
                                            (asset.bytes / 1024).max(1),
                                            asset.ref_count
                                        )
                                    } else {
                                        format!(
                                            "{kind_lbl} · {} · {} KB · 引用 {} 次",
                                            asset.file_name,
                                            (asset.bytes / 1024).max(1),
                                            asset.ref_count
                                        )
                                    },
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    BohrButton::new(
                                        format!("{}-asset-bind-{}", self.id, asset.id),
                                        crate::l(locale, "绑定到当前节点", "Bind to selected node"),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(target_node_id.is_empty())
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_bind {
                                            cb(DspLibraryOp::BindAsset(aid_bind.clone(), nid_bind.clone()), w, a);
                                        }
                                    }),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("{}-asset-remove-{}", self.id, asset.id),
                                        crate::l(locale, "删除", "Delete"),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_del {
                                            cb(DspLibraryOp::RemoveAsset(aid_del.clone()), w, a);
                                        }
                                    }),
                                ),
                        ),
                );
            }
        }

        let mut roots_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0));
        for root in &model.vst3_scan_roots {
            let root_del = root.clone();
            let on_rm_root = self.actions.on_vst3_op.clone();
            roots_row = roots_row.child(
                div()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(7.0))
                    .bg(subtle_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(ThemeIcon::new(ThemeIconSlot::LibraryFolder).size(px(13.0)).color(muted))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(root.clone()),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!("{}-rm-root-{}", self.id, root))))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_rm_root {
                                    cb(DspVst3Op::RemoveRoot(root_del.clone()), w, a);
                                }
                            })
                            .child("×"),
                    ),
            );
        }
        let on_add_root = self.actions.on_vst3_op.clone();
        roots_row = roots_row.child(
            BohrButton::new(
                format!("{}-vst3-add-root", self.id),
                crate::l(locale, "＋ 添加目录", "+ Add folder"),
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Secondary)
            .on_click(move |_, w, a| {
                if let Some(cb) = &on_add_root {
                    cb(DspVst3Op::AddRoot, w, a);
                }
            }),
        );

        let mut vst3_list = div().flex().flex_col().gap(px(8.0));
        if model.vst3_catalog.is_empty() {
            vst3_list = vst3_list.child(
                div()
                    .w_full()
                    .py(px(28.0))
                    .rounded(px(8.0))
                    .bg(rgba(0xffffff03))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(ui_svg_icon(ui_svgs::CUBE_3D, px(22.0), muted))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::l(locale, "尚未扫描结果", "No scan results yet")),
                    ),
            );
        } else {
            for slot in &model.vst3_catalog {
                let is_q = slot.quarantined || slot.status == "quarantined";
                let cid_unq = slot.catalog_id.clone();
                let cid_en = slot.catalog_id.clone();
                let on_unq = self.actions.on_vst3_op.clone();
                let on_en = self.actions.on_vst3_op.clone();
                let on_assign = self.actions.on_assign_vst3.clone();
                let cid_ass = slot.catalog_id.clone();
                let nid_ass = target_node_id.clone();
                let can_assign_vst3 = selected_node.is_some_and(|n| n.kind == DspNodeKind::Vst3Plugin);
                vst3_list = vst3_list.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(if is_q { rgb(0xf59e0b) } else { border_c })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(ink)
                                                .child(format!("{} · {}", slot.name, slot.vendor)),
                                        )
                                        .when(slot.has_editor, |el| {
                                            el.child(crate::workspaces::badge_pill(
                                                crate::l(locale, "原生界面", "Native UI"),
                                                pal.primary,
                                                pal.primary_soft,
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if is_q { rgb(0xfbbf24) } else { muted })
                                        .child(if locale.is_en() {
                                            format!("{} · Status: {}", slot.path, slot.status)
                                        } else {
                                            format!("{} · 状态: {}", slot.path, slot.status)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .when(is_q, |el| {
                                    el.child(
                                        BohrButton::new(
                                            format!("{}-lib-unq-{}", self.id, slot.catalog_id),
                                            crate::l(locale, "解除隔离", "Unquarantine"),
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_unq {
                                                cb(DspVst3Op::Unquarantine(cid_unq.clone()), w, a);
                                            }
                                        }),
                                    )
                                })
                                .child({
                                    let slot_enabled = slot.enabled;
                                    BohrButton::new(
                                        format!("{}-lib-en-{}", self.id, slot.catalog_id),
                                        if slot_enabled {
                                            crate::l(locale, "禁用", "Disable")
                                        } else {
                                            crate::l(locale, "启用", "Enable")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_en {
                                            cb(DspVst3Op::SetPluginEnabled(cid_en.clone(), !slot_enabled), w, a);
                                        }
                                    })
                                })
                                .when(can_assign_vst3, |el| {
                                    el.child(
                                        BohrButton::new(
                                            format!("{}-lib-bindv3-{}", self.id, slot.catalog_id),
                                            crate::l(locale, "加载到节点", "Load into node"),
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Primary)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_assign {
                                                cb(nid_ass.clone(), cid_ass.clone(), w, a);
                                            }
                                        }),
                                    )
                                }),
                        ),
                );
            }
        }

        let on_imp_ir = self.actions.on_library_op.clone();
        let on_imp_eq = self.actions.on_library_op.clone();
        let on_imp_v3p = self.actions.on_library_op.clone();
        let on_imp_v3s = self.actions.on_library_op.clone();
        let on_search_assets = self.actions.on_library_op.clone();
        let on_tog_vst3 = self.actions.on_vst3_op.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .px(px(28.0))
            .pt(px(12.0))
            // Save bar
            .child(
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
                                BohrButton::new(format!("{}-lib-undo", self.id), "↺")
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
                                BohrButton::new(format!("{}-lib-redo", self.id), "↻")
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
                                    format!("{}-lib-revert", self.id),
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
                                    format!("{}-lib-apply", self.id),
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
                    ),
            )
            // Main container
            .child(
                div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(10.0))
                    .bg(panel_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    // Binding target banner
                    .child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(12.0))
                            .rounded(px(8.0))
                            .bg(rgba(0xffffff05))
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
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .size(px(6.5))
                                            .rounded_full()
                                            .bg(if target_supports_bind { rgb(0x22c55e) } else { rgba(0x00000000) })
                                            .border_1()
                                            .border_color(muted),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(if locale.is_en() {
                                                        format!(
                                                            "Bind Target · {target_node_label} · {current_scene_name}"
                                                        )
                                                    } else {
                                                        format!(
                                                            "绑定目标 · {target_node_label} · {current_scene_name}"
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(if target_supports_bind {
                                                        crate::l(
                                                            locale,
                                                            "可直接点击下方资料的「绑定到当前节点」应用到效果链。",
                                                            "Click \"Bind to selected node\" on any asset below to apply it to the signal chain.",
                                                        )
                                                    } else {
                                                        crate::l(
                                                            locale,
                                                            "当前节点不使用外部资料。选择参数均衡器、卷积或 VST3 节点即可绑定。",
                                                            "This node does not use external assets. Select a Parametric EQ, Convolver, or VST3 node to bind.",
                                                        )
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-lib-gorack", self.id),
                                    crate::l(locale, "前往效果链", "Go to Rack"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_go_rack {
                                        cb(AudioWorkspaceTab::DspRack, w, a);
                                    }
                                }),
                            ),
                    )
                    // 校正资料 section
                    .child(
                        div()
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
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(14.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(crate::l(locale, "校正资料", "Correction Assets")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child(model.assets.len().to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-ir-import", self.id),
                                                    crate::l(locale, "+  导入 IR", "+  Import IR"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_ir {
                                                        cb(DspLibraryOp::ImportIr, w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-eq", self.id),
                                                    crate::l(locale, "+  导入 EQ 校正", "+  Import EQ Correction"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_eq {
                                                        cb(DspLibraryOp::ImportCorrection, w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-v3p", self.id),
                                                    crate::l(locale, "+  VST3 预设", "+  VST3 Preset"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_v3p {
                                                        cb(DspLibraryOp::ImportVst3Asset("vst3Preset".into()), w, a);
                                                    }
                                                }),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-imp-v3s", self.id),
                                                    crate::l(locale, "+  VST3 状态", "+  VST3 State"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_imp_v3s {
                                                        cb(DspLibraryOp::ImportVst3Asset("vst3State".into()), w, a);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child({
                                        let mut bar = div()
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0));
                                        for (key, lbl, cnt) in [
                                            ("all", crate::l(locale, "全部", "All"), model.assets.len()),
                                            ("convolverIr", crate::l(locale, "脉冲响应", "Impulse Response"), count_kind("convolverIr")),
                                            ("correctionProfile", crate::l(locale, "EQ 校正", "EQ Correction"), count_kind("correctionProfile")),
                                            ("vst3Preset", crate::l(locale, "VST3 预设", "VST3 Preset"), count_kind("vst3Preset")),
                                            ("vst3State", crate::l(locale, "VST3 状态", "VST3 State"), count_kind("vst3State")),
                                        ] {
                                            let active = model.asset_filter == key;
                                            let on_f = self.actions.on_library_op.clone();
                                            let k_str = key.to_string();
                                            bar = bar.child(
                                                BohrButton::new(
                                                    format!("{}-lib-f-{key}", self.id),
                                                    format!("{lbl}  {cnt}"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .active(active)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_f {
                                                        cb(DspLibraryOp::SetFilter(k_str.clone()), w, a);
                                                    }
                                                }),
                                            );
                                        }
                                        bar
                                    })
                                    .child(
                                        div().w(px(230.0)).child(
                                            SearchField::new(
                                                format!("{}-lib-search", self.id),
                                                model.asset_query.clone(),
                                            )
                                            .placeholder(crate::l(locale, "搜索资料...", "Search assets..."))
                                            .on_change(move |q, w, a| {
                                                if let Some(cb) = &on_search_assets {
                                                    cb(DspLibraryOp::SetQuery(q), w, a);
                                                }
                                            }),
                                        ),
                                    ),
                            )
                            .child(assets_panel),
                    )
                    .child(div().w_full().h(px(1.0)).bg(border_c))
                    // 插件管理 VST3 section
                    .child(
                        div()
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
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(14.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(crate::l(locale, "插件管理", "Plugin Manager")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(muted)
                                                    .child(model.vst3_catalog.len().to_string()),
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
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        BohrSwitch::new(
                                                            format!("{}-lib-vst3-en", self.id),
                                                            model.vst3_enabled,
                                                        )
                                                        .size(BohrSwitchSize::Md)
                                                        .subtle_off(true)
                                                        .on_toggle(move |v, w, a| {
                                                            if let Some(cb) = &on_tog_vst3 {
                                                                cb(DspVst3Op::ToggleEnabled(v), w, a);
                                                            }
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(muted)
                                                            .child(crate::l(locale, "启用 VST3", "Enable VST3")),
                                                    ),
                                            )
                                            .child(
                                                BohrButton::new(
                                                    format!("{}-lib-scan-vst3", self.id),
                                                    crate::l(locale, "↻  扫描插件", "↻  Scan Plugins"),
                                                )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .on_click(move |_, w, a| {
                                                    if let Some(cb) = &on_scan_vst3 {
                                                        cb(w, a);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .p(px(14.0))
                                    .rounded(px(8.0))
                                    .bg(rgba(0xffffff03))
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(crate::l(locale, "扫描目录", "Scan Folders")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(crate::l(
                                                        locale,
                                                        "插件仅在这些目录中查找",
                                                        "Plugins are searched only in these folders",
                                                    )),
                                            ),
                                    )
                                    .child(roots_row),
                            )
                            .child(vst3_list),
                    ),
            )
    }
}
