use super::*;

impl AudioWorkspaceView {
    pub(super) fn inspector_header_layout(model: &DspWorkspaceModel, has_selected_node: bool) -> (bool, bool) {
        let is_rules_tab = model.rack_inspector_tab == DspRackInspectorTab::SceneRules;
        let show_node_reset = !is_rules_tab && has_selected_node;
        (is_rules_tab, show_node_reset)
    }

    pub(super) fn render_selected_node_inspector(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let model = &self.model;
        let dark = pal.is_dark;
        let border_c = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let subtle_bg = if dark {
            rgba(0xffffff07)
        } else {
            rgba(0x0f172a06)
        };
        let muted = if dark { rgb(0x8a93a6) } else { rgb(0x64748b) };
        let ink = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };

        let selected = model
            .selected_node_id
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id))
            .or_else(|| model.nodes.first());
        let (is_rules_tab, show_node_reset) = Self::inspector_header_layout(model, selected.is_some());
        let on_tab_params = self.actions.on_scene_op.clone();
        let on_tab_rules = self.actions.on_scene_op.clone();
        let on_reset_node = self.actions.on_reset_node_params.clone();
        let reset_node_id = selected.map(|n| n.id.clone());

        let segmented = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .p(px(3.0))
                    .rounded(px(9.0))
                    .bg(subtle_bg)
                    .border_1()
                    .border_color(border_c)
                    .child({
                        let audit_id = format!("{}-insp-params", self.id);
                        let id_rec = audit_id.clone();
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(if !is_rules_tab {
                                rgba(0xffffff12)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if !is_rules_tab {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if !is_rules_tab { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_tab_params {
                                    cb(DspSceneOp::SetInspectorTab(DspRackInspectorTab::Params), w, a);
                                }
                            })
                            .child(crate::l(locale, "处理器参数", "Processor Parameters"))
                    })
                    .child({
                        let audit_id = format!("{}-insp-rules", self.id);
                        let id_rec = audit_id.clone();
                        let alias_id = format!("{}-scene-rule-tab", self.id);
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(id_rec.clone(), b.clone(), cx);
                                crate::audit::record(alias_id.clone(), b, cx);
                            })
                            .id(ElementId::Name(SharedString::from(audit_id)))
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(if is_rules_tab {
                                rgba(0xffffff12)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if is_rules_tab {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_rules_tab { ink } else { muted })
                            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                if let Some(cb) = &on_tab_rules {
                                    cb(DspSceneOp::SetInspectorTab(DspRackInspectorTab::SceneRules), w, a);
                                }
                            })
                            .child(crate::l(locale, "场景规则", "Scene Rules"))
                    }),
            )
            .when(show_node_reset, |this| {
                let Some(nid_reset) = reset_node_id.clone() else {
                    return this;
                };
                let audit_id = format!("{}-node-reset", self.id);
                let id_rec = audit_id.clone();
                let on_reset_node = on_reset_node.clone();
                this.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            crate::audit::record(id_rec.clone(), b, cx);
                        })
                        .id(ElementId::Name(SharedString::from(audit_id)))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &on_reset_node {
                                cb(nid_reset.clone(), w, a);
                            }
                        })
                        .child(crate::l(locale, "↻  重置参数", "↻  Reset params")),
                )
            });

        if is_rules_tab {
            return div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(segmented)
                .child(self.render_scene_rules_inspector(pal, locale));
        }

        let Some(node) = selected else {
            return div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(segmented)
                .child(section_heading(
                    crate::l(locale, "处理器参数", "Processor Parameters"),
                    crate::l(
                        locale,
                        "从左侧信号链选择一个节点以查看或编辑其参数",
                        "Select a node from the signal chain on the left to view or edit its parameters",
                    ),
                    pal,
                ));
        };

        let on_tog_node = self.actions.on_toggle_node.clone();
        let nid_tog = node.id.clone();

        let mut container = div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            // Segmented header (`[处理器参数 | 场景规则]` + `↻ 重置参数`)
            .child(segmented)
            // Selected processor hero header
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
                            .gap(px(14.0))
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded(px(11.0))
                                    .bg(subtle_bg)
                                    .border_1()
                                    .border_color(border_c)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ThemeIcon::new(node.kind.icon_slot())
                                            .size(px(20.0))
                                            .color(ink),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(node.kind.category().localized_label(locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ink)
                                            .child(node.kind.localized_label(locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(node.kind.localized_description(locale)),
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
                                BohrSwitch::new(
                                    format!("{}-insp-en", self.id),
                                    node.enabled && !model.direct_mode,
                                )
                                .size(BohrSwitchSize::Md)
                                .subtle_off(true)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_node {
                                        cb(nid_tog.clone(), v, w, a);
                                    }
                                }),
                            )
                            .child(div().text_size(px(11.5)).text_color(muted).child(
                                if node.enabled && !model.direct_mode {
                                    crate::l(locale, "处理中", "Active")
                                } else {
                                    crate::l(locale, "已旁路", "Bypassed")
                                },
                            )),
                    ),
            );

        let num_param = |c: &mut gpui::Div, key: &'static str, title: &'static str, unit: &'static str, default: f64, min: f64, max: f64, step: f64| {
            let cb = self.actions.on_number_param.clone();
            let id = node.id.clone();
            *c = std::mem::replace(c, div()).child(labeled_slider_row(
                format!("{}-p-{key}", self.id),
                title,
                unit,
                node.params.get(key).and_then(|v| v.as_f64()).unwrap_or(default),
                min,
                max,
                step,
                false,
                move |v, w, cx| {
                    if let Some(cb) = &cb {
                        cb(id.clone(), key.to_owned(), v, w, cx);
                    }
                },
                pal,
            ));
        };

        match node.kind {
            DspNodeKind::ReplayGain => {
                let mode_val = node.params.get("mode").and_then(|v| v.as_str()).unwrap_or("track").to_string();
                let open_rg = model.open_dropdown.as_deref() == Some("rg-mode");
                let on_tog_rg = self.actions.on_toggle_dropdown.clone();
                let on_mode = self.actions.on_node_param.clone();
                let nid_m = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-rg-mode", self.id),
                    crate::l(locale, "响度模式", "ReplayGain mode"),
                    crate::l(
                        locale,
                        "选择音轨增益、专辑增益或关闭标签应用",
                        "Choose track gain, album gain, or disable tag gain",
                    ),
                    mode_val,
                    vec![
                        SelectOption::new("track", crate::l(locale, "曲目 (Track)", "Track")),
                        SelectOption::new("album", crate::l(locale, "专辑 (Album)", "Album")),
                        SelectOption::new("off", crate::l(locale, "仅前级增益", "Preamp only")),
                    ],
                    open_rg,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_rg {
                            cb(open.then(|| "rg-mode".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_mode {
                            cb(nid_m.clone(), "mode".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                num_param(
                    &mut container,
                    "preampDb",
                    crate::l(locale, "前级增益", "Preamp"),
                    "dB",
                    0.,
                    -24.,
                    24.,
                    0.1,
                );
                num_param(
                    &mut container,
                    "fallbackDb",
                    crate::l(locale, "无响度标签时的增益", "Fallback gain"),
                    "dB",
                    0.,
                    -24.,
                    24.,
                    0.1,
                );
                let clip_on = node.params.get("clip").and_then(|v| v.as_bool()).unwrap_or(true);
                let on_clip = self.actions.on_node_param.clone();
                let nid_c = node.id.clone();
                container = container.child(labeled_switch_row(
                    format!("{}-rg-clip", self.id),
                    crate::l(locale, "防削波保护 (Clip Prevention)", "Clip prevention"),
                    crate::l(
                        locale,
                        "当正增益导致峰值超过 0 dBFS 时自动回退",
                        "Automatically reduce positive gain when peaks would exceed 0 dBFS",
                    ),
                    clip_on,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_clip {
                            cb(nid_c.clone(), "clip".into(), serde_json::json!(v), w, a);
                        }
                    },
                    pal,
                ));
            }
            DspNodeKind::Crossfeed => {
                let algo = node.params.get("algorithm").and_then(|v| v.as_str()).unwrap_or("custom").to_string();
                let open_cf = model.open_dropdown.as_deref() == Some("cf-algo");
                let on_tog_cf = self.actions.on_toggle_dropdown.clone();
                let on_algo = self.actions.on_node_param.clone();
                let nid_a = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-cf-algo", self.id),
                    crate::l(locale, "算法预设", "Crossfeed preset"),
                    crate::l(
                        locale,
                        "选择耳机交叉馈电曲线模型",
                        "Choose headphone crossfeed curve model",
                    ),
                    algo,
                    vec![
                        SelectOption::new("custom", crate::l(locale, "自定义 (Custom)", "Custom")),
                        SelectOption::new("cmoy", "Chu Moy"),
                        SelectOption::new("meier", "Jan Meier"),
                        SelectOption::new("jmeier", "Meier II"),
                    ],
                    open_cf,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_cf {
                            cb(open.then(|| "cf-algo".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_algo {
                            cb(nid_a.clone(), "algorithm".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                num_param(
                    &mut container,
                    "strength",
                    crate::l(locale, "交叉馈电强度", "Strength"),
                    "",
                    0.35,
                    0.,
                    1.,
                    0.01,
                );
                num_param(
                    &mut container,
                    "delayMs",
                    crate::l(locale, "延时", "Delay"),
                    "ms",
                    0.35,
                    0.05,
                    2.,
                    0.01,
                );
                num_param(
                    &mut container,
                    "cutoffHz",
                    crate::l(locale, "截止频率", "Cutoff"),
                    "Hz",
                    700.,
                    80.,
                    4000.,
                    10.,
                );
            }
            DspNodeKind::Convolver => {
                let nid_ir = node.id.clone();
                let on_ir = self.actions.on_import_convolver_ir.clone();
                let path_text = if node.convolver.impulse_path.is_empty() {
                    crate::l(locale, "未加载脉冲响应 (IR)", "No impulse response (IR) loaded")
                        .to_string()
                } else {
                    node.convolver.impulse_path.clone()
                };
                let ir_assets: Vec<SelectOption> = model
                    .assets
                    .iter()
                    .filter(|a| a.kind == "convolverIr")
                    .map(|a| SelectOption::new(a.id.clone(), format!("{} ({})", a.name, a.file_name)))
                    .collect();
                let open_ir_lib = model.open_dropdown.as_deref() == Some("conv-ir-asset");
                let on_tog_ir_lib = self.actions.on_toggle_dropdown.clone();
                let on_bind_ir = self.actions.on_library_op.clone();
                let nid_bind = node.id.clone();

                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().text_size(px(12.0)).text_color(muted).child(path_text))
                            .child(
                                BohrButton::new(
                                    format!("{}-ir-load", self.id),
                                    crate::l(locale, "加载 IR 文件", "Load IR file"),
                                )
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .icon(ThemeIconSlot::LibraryFolder)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_ir {
                                            cb(nid_ir.clone(), w, a);
                                        }
                                    }),
                            ),
                    )
                    .when(!ir_assets.is_empty(), |el| {
                        el.child(labeled_select_row(
                            format!("{}-conv-asset", self.id),
                            crate::l(locale, "资料库 IR 绑定", "Library IR binding"),
                            crate::l(
                                locale,
                                "直接从已导入的脉冲响应资料中选择",
                                "Pick directly from imported IR assets",
                            ),
                            node.convolver.impulse_asset_id.clone(),
                            ir_assets,
                            open_ir_lib,
                            false,
                            move |open, w, a| {
                                if let Some(cb) = &on_tog_ir_lib {
                                    cb(open.then(|| "conv-ir-asset".into()), w, a);
                                }
                            },
                            move |asset_id, w, a| {
                                if let Some(cb) = &on_bind_ir {
                                    cb(DspLibraryOp::BindAsset(asset_id.to_string(), nid_bind.clone()), w, a);
                                }
                            },
                            pal,
                        ))
                    })
                    .child(labeled_slider_row(
                        format!("{}-conv-wet", self.id),
                        crate::l(locale, "湿声比例 (Wet)", "Wet mix"),
                        "",
                        node.convolver.wet,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.wet = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-dry", self.id),
                        crate::l(locale, "干声直通 (Dry)", "Dry mix"),
                        "",
                        node.convolver.dry,
                        0.0,
                        1.0,
                        0.01,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.dry = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-gain", self.id),
                        crate::l(locale, "卷积增益 (Gain)", "Gain"),
                        "dB",
                        node.convolver.gain_db,
                        -24.0,
                        12.0,
                        0.1,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.gain_db = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_slider_row(
                        format!("{}-conv-delay", self.id),
                        crate::l(locale, "前置延时 (Delay)", "Pre-delay"),
                        "ms",
                        node.convolver.delay_ms,
                        0.0,
                        200.0,
                        0.5,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.delay_ms = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_switch_row(
                        format!("{}-conv-pol", self.id),
                        crate::l(locale, "极性反转 (Polarity Invert)", "Polarity invert"),
                        crate::l(locale, "将卷积输出反相 180°", "Invert convolver output by 180°"),
                        node.convolver.polarity_inverted,
                        false,
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.polarity_inverted = v;
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_select_row(
                        format!("{}-conv-part", self.id),
                        crate::l(locale, "分区块大小 (Partition Size)", "Partition size"),
                        crate::l(
                            locale,
                            "较小分块降低延迟，较大分块降低 CPU 占用",
                            "Smaller partitions lower latency; larger ones reduce CPU usage",
                        ),
                        node.convolver.partition_size.to_string(),
                        [256_u32, 512, 1024, 2048, 4096]
                            .into_iter()
                            .map(|n| SelectOption::new(n.to_string(), format!("{n} frames")))
                            .collect(),
                        model.open_dropdown.as_deref() == Some("conv-part"),
                        false,
                        {
                            let on_tog = self.actions.on_toggle_dropdown.clone();
                            move |open, w, a| {
                                if let Some(cb) = &on_tog {
                                    cb(open.then(|| "conv-part".into()), w, a);
                                }
                            }
                        },
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.partition_size = v.parse().unwrap_or(1024);
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .child(labeled_select_row(
                        format!("{}-conv-routing", self.id),
                        crate::l(locale, "声道路由模式", "Channel routing mode"),
                        crate::l(
                            locale,
                            "控制单/立体声/多声道脉冲响应映射方式",
                            "Control mono/stereo/multichannel IR mapping",
                        ),
                        match node.convolver.routing_mode {
                            ConvolverRoutingMode::Diagonal => "diagonal",
                            ConvolverRoutingMode::MonoToMany => "monoToMany",
                            ConvolverRoutingMode::Matrix => "matrix",
                        },
                        vec![
                            SelectOption::new(
                                "diagonal",
                                crate::l(locale, "对角直通 (Diagonal)", "Diagonal"),
                            ),
                            SelectOption::new(
                                "monoToMany",
                                crate::l(locale, "单声道分配 (Mono → Many)", "Mono → Many"),
                            ),
                            SelectOption::new(
                                "matrix",
                                crate::l(locale, "自定义路由矩阵 (Matrix)", "Custom Matrix"),
                            ),
                        ],
                        model.open_dropdown.as_deref() == Some("conv-routing"),
                        false,
                        {
                            let on_tog = self.actions.on_toggle_dropdown.clone();
                            move |open, w, a| {
                                if let Some(cb) = &on_tog {
                                    cb(open.then(|| "conv-routing".into()), w, a);
                                }
                            }
                        },
                        {
                            let conv = node.convolver.clone();
                            let nid = node.id.clone();
                            let cb = self.actions.on_update_convolver.clone();
                            move |v, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = conv.clone();
                                    next.routing_mode = match v.as_ref() {
                                        "monoToMany" => ConvolverRoutingMode::MonoToMany,
                                        "matrix" => ConvolverRoutingMode::Matrix,
                                        _ => ConvolverRoutingMode::Diagonal,
                                    };
                                    cb(nid.clone(), next, w, a);
                                }
                            }
                        },
                        pal,
                    ))
                    .when(node.convolver.routing_mode == ConvolverRoutingMode::Matrix, |el| {
                        let mat = if node.convolver.matrix.len() >= 2 && node.convolver.matrix[0].len() >= 2 && node.convolver.matrix[1].len() >= 2 {
                            node.convolver.matrix.clone()
                        } else {
                            vec![vec![1.0, 0.0], vec![0.0, 1.0]]
                        };
                        let mut box_el = div().flex().flex_col().gap(px(6.0));
                        for (r, r_lbl) in [(0usize, "L"), (1usize, "R")] {
                            for (c_idx, c_lbl) in [(0usize, "L"), (1usize, "R")] {
                                let conv = node.convolver.clone();
                                let nid = node.id.clone();
                                let cb = self.actions.on_update_convolver.clone();
                                let m_copy = mat.clone();
                                box_el = box_el.child(labeled_slider_row(
                                    format!("{}-conv-m-{r}-{c_idx}", self.id),
                                    if locale.is_en() {
                                        format!("Matrix {r_lbl} → {c_lbl}")
                                    } else {
                                        format!("矩阵 {r_lbl} → {c_lbl}")
                                    },
                                    "",
                                    mat[r][c_idx],
                                    -1.0,
                                    1.0,
                                    0.05,
                                    false,
                                    move |v, w, a| {
                                        if let Some(cb) = &cb {
                                            let mut next = conv.clone();
                                            let mut next_m = m_copy.clone();
                                            next_m[r][c_idx] = v;
                                            next.matrix = next_m;
                                            cb(nid.clone(), next, w, a);
                                        }
                                    },
                                    pal,
                                ));
                            }
                        }
                        el.child(box_el)
                    });
            }
            DspNodeKind::StereoField => {
                let sf = &node.stereo_field;
                let nid = &node.id;
                let fields: [(&str, &str, f64, f64, f64, f64, fn(&mut StereoFieldView, f64)); 4] = [
                    (
                        crate::l(locale, "立体声宽度", "Stereo width"),
                        "x",
                        sf.width,
                        0.0,
                        2.5,
                        0.05,
                        |s, v| s.width = v,
                    ),
                    (
                        crate::l(locale, "声像平衡", "Balance"),
                        "",
                        sf.balance,
                        -1.0,
                        1.0,
                        0.02,
                        |s, v| s.balance = v,
                    ),
                    (
                        crate::l(locale, "中置增益 (Mid)", "Mid gain"),
                        "dB",
                        sf.mid_gain_db,
                        -12.0,
                        12.0,
                        0.2,
                        |s, v| s.mid_gain_db = v,
                    ),
                    (
                        crate::l(locale, "侧翼增益 (Side)", "Side gain"),
                        "dB",
                        sf.side_gain_db,
                        -12.0,
                        12.0,
                        0.2,
                        |s, v| s.side_gain_db = v,
                    ),
                ];
                for (idx, (label, suffix, val, min, max, step, mutator)) in
                    fields.into_iter().enumerate()
                {
                    let base_sf = sf.clone();
                    let node_id = nid.clone();
                    let on_sf = self.actions.on_update_stereo.clone();
                    container = container.child(labeled_slider_row(
                        format!("{}-sf-{idx}", self.id),
                        label,
                        suffix,
                        val,
                        min,
                        max,
                        step,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &on_sf {
                                let mut next = base_sf.clone();
                                mutator(&mut next, v);
                                cb(node_id.clone(), next, w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::DynamicEqualizer => {
                let bands_count = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let first_band = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({
                        "frequency": 1000.0,
                        "gainDb": 0.0,
                        "q": 1.4,
                        "thresholdDb": -24.0,
                        "ratio": 2.0,
                        "attackMs": 10.0,
                        "releaseMs": 100.0,
                        "enabled": true
                    }));
                let add_band = self.actions.on_node_param.clone();
                let nid_add = node.id.clone();
                let mut current_bands = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if current_bands.is_empty() {
                    current_bands.push(first_band.clone());
                }
                container = container.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(muted).child(if locale.is_en() {
                            format!("Dynamic bands: {bands_count} (editing primary band #1)")
                        } else {
                            format!("动态频段数：{bands_count}（调节主动态频段 #1）")
                        }))
                        .child(
                            BohrButton::new(
                                format!("{}-dyneq-add", self.id),
                                crate::l(locale, "＋ 添加/初始化频段", "+ Add / init band"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click({
                                    let bands_before = current_bands.clone();
                                    let base = first_band.clone();
                                    move |_, w, a| {
                                        if let Some(cb) = &add_band {
                                            let mut next = bands_before.clone();
                                            if bands_count > 0 {
                                                next.push(base.clone());
                                            }
                                            cb(nid_add.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                                        }
                                    }
                                }),
                        ),
                );
                for &(k, title, unit, def, min, max, step) in &[
                    ("frequency", crate::l(locale, "中心频率", "Center frequency"), "Hz", 1000.0, 20.0, 20000.0, 10.0),
                    ("gainDb", crate::l(locale, "最大动态增益", "Max dynamic gain"), "dB", 0.0, -18.0, 18.0, 0.2),
                    ("q", crate::l(locale, "带宽 Q", "Q factor"), "", 1.4, 0.2, 12.0, 0.1),
                    ("thresholdDb", crate::l(locale, "触发阈值", "Threshold"), "dB", -24.0, -60.0, 0.0, 0.5),
                    ("ratio", crate::l(locale, "动态比率", "Ratio"), ":1", 2.0, 1.0, 12.0, 0.2),
                    ("attackMs", crate::l(locale, "启动时间", "Attack"), "ms", 10.0, 0.5, 100.0, 0.5),
                    ("releaseMs", crate::l(locale, "释放时间", "Release"), "ms", 100.0, 10.0, 1000.0, 5.0),
                ] {
                    let cur_v = first_band.get(k).and_then(|v| v.as_f64()).unwrap_or(def);
                    let cb = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let next_bands = current_bands.clone();
                    container = container.child(labeled_slider_row(
                        format!("{}-dyneq-{k}", self.id),
                        title,
                        unit,
                        cur_v,
                        min,
                        max,
                        step,
                        false,
                        move |val, w, a| {
                            if let Some(cb) = &cb {
                                let mut updated = next_bands.clone();
                                if let Some(obj) = updated[0].as_object_mut() {
                                    obj.insert(k.to_string(), serde_json::json!(val));
                                }
                                cb(nid.clone(), "bands".into(), serde_json::Value::Array(updated), w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::ChannelMatrix => {
                let layout = node.params.get("layout").and_then(|v| v.as_str()).unwrap_or("stereo").to_string();
                let open_cm = model.open_dropdown.as_deref() == Some("cm-layout");
                let on_tog_cm = self.actions.on_toggle_dropdown.clone();
                let on_layout = self.actions.on_node_param.clone();
                let nid_l = node.id.clone();
                container = container.child(labeled_select_row(
                    format!("{}-cm-layout", self.id),
                    crate::l(locale, "目标声道布局", "Target channel layout"),
                    crate::l(
                        locale,
                        "定义混音矩阵输出通道映射",
                        "Define mixer matrix output channel mapping",
                    ),
                    layout,
                    vec![
                        SelectOption::new("stereo", crate::l(locale, "立体声 (Stereo 2.0)", "Stereo 2.0")),
                        SelectOption::new("mono", crate::l(locale, "单声道混缩 (Mono)", "Mono downmix")),
                        SelectOption::new("5.1", crate::l(locale, "环绕 5.1", "Surround 5.1")),
                        SelectOption::new("7.1", crate::l(locale, "环绕 7.1", "Surround 7.1")),
                    ],
                    open_cm,
                    false,
                    move |open, w, a| {
                        if let Some(cb) = &on_tog_cm {
                            cb(open.then(|| "cm-layout".into()), w, a);
                        }
                    },
                    move |v, w, a| {
                        if let Some(cb) = &on_layout {
                            cb(nid_l.clone(), "layout".into(), serde_json::json!(v.as_ref()), w, a);
                        }
                    },
                    pal,
                ));
                let mut mat = node
                    .params
                    .get("matrix")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect::<Vec<_>>())
                    .unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0]);
                while mat.len() < 4 {
                    mat.push(0.0);
                }
                for (idx, lbl) in [
                    (0, crate::l(locale, "L → L 增益", "L → L gain")),
                    (1, crate::l(locale, "R → L 串音", "R → L cross")),
                    (2, crate::l(locale, "L → R 串音", "L → R cross")),
                    (3, crate::l(locale, "R → R 增益", "R → R gain")),
                ] {
                    let cb = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let mat_copy = mat.clone();
                    container = container.child(labeled_slider_row(
                        format!("{}-cm-m-{idx}", self.id),
                        lbl,
                        "",
                        mat[idx],
                        -1.0,
                        1.0,
                        0.05,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb {
                                let mut next = mat_copy.clone();
                                next[idx] = v;
                                cb(nid.clone(), "matrix".into(), serde_json::json!(next), w, a);
                            }
                        },
                        pal,
                    ));
                }
            }
            DspNodeKind::ChannelStrip => {
                let mut chs = node
                    .params
                    .get("channels")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_else(|| {
                        vec![
                            serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}),
                            serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}),
                        ]
                    });
                while chs.len() < 2 {
                    chs.push(serde_json::json!({"gainDb": 0.0, "delayMs": 0.0, "polarityInverted": false, "muted": false}));
                }
                for (idx, ch_lbl) in [
                    (0usize, crate::l(locale, "左声道 (L)", "Left (L)")),
                    (1usize, crate::l(locale, "右声道 (R)", "Right (R)")),
                ] {
                    let gain = chs[idx].get("gainDb").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let delay = chs[idx].get("delayMs").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let pol = chs[idx].get("polarityInverted").and_then(|v| v.as_bool()).unwrap_or(false);
                    let muted_ch = chs[idx].get("muted").and_then(|v| v.as_bool()).unwrap_or(false);
                    let cb_g = self.actions.on_node_param.clone();
                    let cb_d = self.actions.on_node_param.clone();
                    let cb_p = self.actions.on_node_param.clone();
                    let cb_m = self.actions.on_node_param.clone();
                    let nid = node.id.clone();
                    let chs_g = chs.clone();
                    let chs_d = chs.clone();
                    let chs_p = chs.clone();
                    let chs_m = chs.clone();
                    container = container
                        .child(labeled_slider_row(
                            format!("{}-cs-g-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "增益", "Gain")),
                            "dB",
                            gain,
                            -24.0,
                            12.0,
                            0.1,
                            false,
                            move |v, w, a| {
                                if let Some(cb) = &cb_g {
                                    let mut next = chs_g.clone();
                                    if let Some(o) = next[idx].as_object_mut() {
                                        o.insert("gainDb".into(), serde_json::json!(v));
                                    }
                                    cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                }
                            },
                            pal,
                        ))
                        .child(labeled_slider_row(
                            format!("{}-cs-d-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "延时", "Delay")),
                            "ms",
                            delay,
                            0.0,
                            50.0,
                            0.1,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_d {
                                        let mut next = chs_d.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("delayMs".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ))
                        .child(labeled_switch_row(
                            format!("{}-cs-p-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "反相", "Invert")),
                            crate::l(locale, "反转该声道极性", "Invert channel polarity"),
                            pol,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_p {
                                        let mut next = chs_p.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("polarityInverted".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ))
                        .child(labeled_switch_row(
                            format!("{}-cs-m-{idx}", self.id),
                            format!("{ch_lbl} {}", crate::l(locale, "静音", "Mute")),
                            crate::l(locale, "静音此通道输出", "Mute this channel"),
                            muted_ch,
                            false,
                            {
                                let nid = node.id.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb_m {
                                        let mut next = chs_m.clone();
                                        if let Some(o) = next[idx].as_object_mut() {
                                            o.insert("muted".into(), serde_json::json!(v));
                                        }
                                        cb(nid.clone(), "channels".into(), serde_json::Value::Array(next), w, a);
                                    }
                                }
                            },
                            pal,
                        ));
                }
            }
            DspNodeKind::BassManagement => {
                num_param(
                    &mut container,
                    "crossoverHz",
                    crate::l(locale, "分频频率 (Crossover)", "Crossover"),
                    "Hz",
                    80.0,
                    40.0,
                    250.0,
                    2.0,
                );
                num_param(
                    &mut container,
                    "lfeGainDb",
                    crate::l(locale, "低音通道增益 (LFE)", "LFE gain"),
                    "dB",
                    0.0,
                    -12.0,
                    12.0,
                    0.2,
                );
            }
            DspNodeKind::Gate => {
                num_param(
                    &mut container,
                    "thresholdDb",
                    crate::l(locale, "噪声门阈值", "Gate threshold"),
                    "dB",
                    -60.0,
                    -90.0,
                    0.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "开启时间 (Attack)", "Attack"),
                    "ms",
                    2.0,
                    0.1,
                    50.0,
                    0.2,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "关闭时间 (Release)", "Release"),
                    "ms",
                    120.0,
                    10.0,
                    1000.0,
                    5.0,
                );
            }
            DspNodeKind::Compressor => {
                num_param(
                    &mut container,
                    "thresholdDb",
                    crate::l(locale, "压缩阈值", "Threshold"),
                    "dB",
                    -18.0,
                    -60.0,
                    0.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "ratio",
                    crate::l(locale, "压缩比 (Ratio)", "Ratio"),
                    ":1",
                    2.0,
                    1.0,
                    20.0,
                    0.2,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "启动时间 (Attack)", "Attack"),
                    "ms",
                    15.0,
                    0.1,
                    100.0,
                    0.5,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "释放时间 (Release)", "Release"),
                    "ms",
                    180.0,
                    10.0,
                    1000.0,
                    5.0,
                );
                num_param(
                    &mut container,
                    "makeupDb",
                    crate::l(locale, "补偿增益 (Makeup)", "Makeup gain"),
                    "dB",
                    0.0,
                    -12.0,
                    24.0,
                    0.2,
                );
            }
            DspNodeKind::MultibandCompressor => {
                let xover = node
                    .params
                    .get("crossoversHz")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_f64())
                    .unwrap_or(240.0);
                let cb_x = self.actions.on_node_param.clone();
                let nid_x = node.id.clone();
                container = container.child(labeled_slider_row(
                    format!("{}-mbc-xover", self.id),
                    crate::l(locale, "低/高频分频点", "Low/High crossover"),
                    "Hz",
                    xover,
                    60.0,
                    4000.0,
                    10.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &cb_x {
                            cb(nid_x.clone(), "crossoversHz".into(), serde_json::json!([v]), w, a);
                        }
                    },
                    pal,
                ));
                let mut bands = node
                    .params
                    .get("bands")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_else(|| {
                        vec![
                            serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}),
                            serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}),
                        ]
                    });
                while bands.len() < 2 {
                    bands.push(serde_json::json!({"thresholdDb": -18.0, "ratio": 2.0, "attackMs": 15.0, "releaseMs": 180.0, "makeupDb": 0.0, "enabled": true}));
                }
                for (b_idx, b_lbl) in [
                    (0usize, crate::l(locale, "低频段", "Low band")),
                    (1usize, crate::l(locale, "中高频段", "Mid/High band")),
                ] {
                    let b_en = bands[b_idx].get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                    let cb_en = self.actions.on_node_param.clone();
                    let nid_en = node.id.clone();
                    let bands_en = bands.clone();
                    container = container.child(labeled_switch_row(
                        format!("{}-mbc-en-{b_idx}", self.id),
                        if locale.is_en() {
                            format!("{b_lbl} enabled")
                        } else {
                            format!("{b_lbl} 启用")
                        },
                        crate::l(locale, "开关该频段的动态压缩", "Toggle dynamics for this band"),
                        b_en,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb_en {
                                let mut next = bands_en.clone();
                                if let Some(o) = next[b_idx].as_object_mut() {
                                    o.insert("enabled".into(), serde_json::json!(v));
                                }
                                cb(nid_en.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                            }
                        },
                        pal,
                    ));
                    for &(k, title, unit, def, min, max, step) in &[
                        ("thresholdDb", crate::l(locale, "阈值", "Threshold"), "dB", -18.0, -60.0, 0.0, 0.5),
                        ("ratio", crate::l(locale, "比率", "Ratio"), ":1", 2.0, 1.0, 20.0, 0.2),
                        ("makeupDb", crate::l(locale, "补偿增益", "Makeup"), "dB", 0.0, -12.0, 24.0, 0.2),
                    ] {
                        let cur = bands[b_idx].get(k).and_then(|v| v.as_f64()).unwrap_or(def);
                        let cb_p = self.actions.on_node_param.clone();
                        let nid_p = node.id.clone();
                        let bands_p = bands.clone();
                        container = container.child(labeled_slider_row(
                            format!("{}-mbc-{b_idx}-{k}", self.id),
                            format!("{b_lbl} {title}"),
                            unit,
                            cur,
                            min,
                            max,
                            step,
                            false,
                            move |v, w, a| {
                                if let Some(cb) = &cb_p {
                                    let mut next = bands_p.clone();
                                    if let Some(o) = next[b_idx].as_object_mut() {
                                        o.insert(k.into(), serde_json::json!(v));
                                    }
                                    cb(nid_p.clone(), "bands".into(), serde_json::Value::Array(next), w, a);
                                }
                            },
                            pal,
                        ));
                    }
                }
            }
            DspNodeKind::LoudnessContour => {
                num_param(
                    &mut container,
                    "amount",
                    crate::l(locale, "等响度补偿强度", "Contour amount"),
                    "",
                    0.0,
                    0.0,
                    1.0,
                    0.02,
                );
                num_param(
                    &mut container,
                    "referenceVolume",
                    crate::l(locale, "参考听音音量", "Reference volume"),
                    "",
                    0.75,
                    0.1,
                    1.0,
                    0.02,
                );
            }
            DspNodeKind::TruePeakLimiter => {
                num_param(
                    &mut container,
                    "ceilingDb",
                    crate::l(locale, "真峰值上限 (Ceiling)", "True-peak ceiling"),
                    "dBTP",
                    -0.1,
                    -6.0,
                    0.0,
                    0.05,
                );
                num_param(
                    &mut container,
                    "attackMs",
                    crate::l(locale, "启动时间", "Attack"),
                    "ms",
                    0.2,
                    0.05,
                    20.0,
                    0.05,
                );
                num_param(
                    &mut container,
                    "releaseMs",
                    crate::l(locale, "释放时间", "Release"),
                    "ms",
                    80.0,
                    10.0,
                    500.0,
                    5.0,
                );
                num_param(
                    &mut container,
                    "lookaheadMs",
                    crate::l(locale, "前瞻窗口 (Lookahead)", "Lookahead"),
                    "ms",
                    1.0,
                    0.0,
                    10.0,
                    0.2,
                );
            }
            DspNodeKind::NativePlugin => {
                let lib_path = node
                    .params
                    .get("libraryPath")
                    .and_then(|v| v.as_str())
                    .unwrap_or_else(|| crate::l(locale, "未加载", "Not loaded"))
                    .to_string();
                let plug_id = node.params.get("pluginId").and_then(|v| v.as_str()).unwrap_or("default").to_string();
                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!("Library: {lib_path} · Plugin ID: {plug_id}")
                                    } else {
                                        format!("扩展库：{lib_path} · 插件 ID：{plug_id}")
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-nat-lib", self.id),
                                    crate::l(locale, "前往资料库管理", "Manage in Library"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click({
                                        let cb = self.actions.on_select_tab.clone();
                                        move |_, w, a| {
                                            if let Some(cb) = &cb {
                                                cb(AudioWorkspaceTab::Library, w, a);
                                            }
                                        }
                                    }),
                            ),
                    );
                num_param(
                    &mut container,
                    "wet",
                    crate::l(locale, "混合比例 (Wet)", "Wet mix"),
                    "",
                    1.0,
                    0.0,
                    1.0,
                    0.01,
                );
                num_param(
                    &mut container,
                    "gainDb",
                    crate::l(locale, "输出增益", "Output gain"),
                    "dB",
                    0.0,
                    -24.0,
                    24.0,
                    0.2,
                );
            }
            DspNodeKind::Meter => {
                let target_lufs = node.params.get("targetLufs").and_then(|v| v.as_f64()).unwrap_or(-14.0);
                let cb_t = self.actions.on_number_param.clone();
                let nid_t = node.id.clone();
                container = container
                    .child(labeled_slider_row(
                        format!("{}-meter-target", self.id),
                        crate::l(locale, "参考目标响度", "Target loudness"),
                        "LUFS",
                        target_lufs,
                        -23.0,
                        0.0,
                        0.5,
                        false,
                        move |v, w, a| {
                            if let Some(cb) = &cb_t {
                                cb(nid_t.clone(), "targetLufs".into(), v, w, a);
                            }
                        },
                        pal,
                    ))
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(subtle_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "Integrated: {} · Momentary: {} · True Peak: {}",
                                    model.overview.lufs_integrated.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
                                    model.overview.lufs_momentary.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    model.overview.true_peak_db.map(|v| format!("{v:.2} dBTP")).unwrap_or_else(|| "—".into()),
                                )
                            } else {
                                format!(
                                    "综合: {} · 瞬时: {} · 真峰值: {}",
                                    model.overview.lufs_integrated.map(|v| format!("{v:.1} LUFS")).unwrap_or_else(|| "—".into()),
                                    model.overview.lufs_momentary.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    model.overview.true_peak_db.map(|v| format!("{v:.2} dBTP")).unwrap_or_else(|| "—".into()),
                                )
                            })
                            .child(
                                BohrButton::new(
                                    format!("{}-meter-ov", self.id),
                                    crate::l(locale, "查看总览仪表", "Open Overview"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click({
                                        let cb = self.actions.on_select_tab.clone();
                                        move |_, w, a| {
                                            if let Some(cb) = &cb {
                                                cb(AudioWorkspaceTab::Overview, w, a);
                                            }
                                        }
                                    }),
                            ),
                    );
            }
            DspNodeKind::Vst3Plugin => {
                let on_scan = self.actions.on_scan_vst3.clone();
                let opts: Vec<SelectOption> = model
                    .vst3_catalog
                    .iter()
                    .map(|e| {
                        SelectOption::new(
                            e.catalog_id.clone(),
                            format!("{} · {} ({})", e.name, e.vendor, e.status),
                        )
                    })
                    .collect();
                let selected_id = node.vst3_catalog_id.clone().unwrap_or_default();
                let selected_entry = model.vst3_catalog.iter().find(|e| e.catalog_id == selected_id);
                let nid_assign = node.id.clone();
                let on_assign = self.actions.on_assign_vst3.clone();
                let on_tog_drop = self.actions.on_toggle_dropdown.clone();
                let open = model.open_dropdown.as_deref() == Some("vst3-slot");
                let state_assets: Vec<SelectOption> = model
                    .assets
                    .iter()
                    .filter(|a| matches!(a.kind.as_str(), "vst3Preset" | "vst3State"))
                    .map(|a| SelectOption::new(a.id.clone(), format!("{} ({})", a.name, a.kind)))
                    .collect();
                let open_state_drop = model.open_dropdown.as_deref() == Some("vst3-state-asset");
                let on_tog_state_drop = self.actions.on_toggle_dropdown.clone();
                let on_vst3_op_state = self.actions.on_vst3_op.clone();
                let nid_state = node.id.clone();

                container = container
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                BohrSelect::new(format!("{}-vst3-sel", self.id), selected_id.clone(), opts)
                                    .open(open)
                                    .flex_1()
                                    .on_toggle(move |is_open, w, a| {
                                        if let Some(cb) = &on_tog_drop {
                                            cb(is_open.then(|| "vst3-slot".to_string()), w, a);
                                        }
                                    })
                                    .on_select(move |val, w, a| {
                                        if let Some(cb) = &on_assign {
                                            cb(nid_assign.clone(), val.to_string(), w, a);
                                        }
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    format!("{}-vst3-scan", self.id),
                                    crate::l(locale, "扫描插件", "Scan plugins"),
                                )
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_scan {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    )
                    .when_some(selected_entry.cloned(), |el, entry| {
                        let on_unq = self.actions.on_vst3_op.clone();
                        let on_en_p = self.actions.on_vst3_op.clone();
                        let cid_u = entry.catalog_id.clone();
                        let cid_e = entry.catalog_id.clone();
                        let is_q = entry.quarantined || entry.status == "quarantined";
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .p(px(8.0))
                                .rounded(px(7.0))
                                .bg(subtle_bg)
                                .border_1()
                                .border_color(if is_q { rgb(0xf59e0b) } else { border_c })
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if is_q { rgb(0xfbbf24) } else { muted })
                                        .child(if locale.is_en() {
                                            format!("{} · Status: {}", entry.path, entry.status)
                                        } else {
                                            format!("{} · 状态: {}", entry.path, entry.status)
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(is_q, |b| {
                                            b.child(
                                                BohrButton::new(
                                                    format!("{}-vst3-unq", self.id),
                                                    crate::l(locale, "解除隔离", "Unquarantine"),
                                                )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Secondary)
                                                    .on_click(move |_, w, a| {
                                                        if let Some(cb) = &on_unq {
                                                            cb(DspVst3Op::Unquarantine(cid_u.clone()), w, a);
                                                        }
                                                    }),
                                            )
                                        })
                                        .child(
                                            BohrButton::new(
                                                format!("{}-vst3-tog-en", self.id),
                                                if entry.enabled {
                                                    crate::l(locale, "禁用插件", "Disable")
                                                } else {
                                                    crate::l(locale, "启用插件", "Enable")
                                                },
                                            )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, w, a| {
                                                if let Some(cb) = &on_en_p {
                                                    cb(DspVst3Op::SetPluginEnabled(cid_e.clone(), !entry.enabled), w, a);
                                                }
                                            }),
                                        ),
                                ),
                        )
                    })
                    .when(!state_assets.is_empty(), |el| {
                        el.child(labeled_select_row(
                            format!("{}-vst3-state-sel", self.id),
                            crate::l(locale, "VST3 预设 / 状态文件", "VST3 preset / state"),
                            crate::l(
                                locale,
                                "绑定资料库中的 .vstpreset / state 状态资产",
                                "Bind a .vstpreset / state asset from the library",
                            ),
                            node.vst3_state_asset_id.clone().unwrap_or_default(),
                            state_assets,
                            open_state_drop,
                            false,
                            move |open, w, a| {
                                if let Some(cb) = &on_tog_state_drop {
                                    cb(open.then(|| "vst3-state-asset".into()), w, a);
                                }
                            },
                            move |val, w, a| {
                                if let Some(cb) = &on_vst3_op_state {
                                    cb(DspVst3Op::AssignStateAsset(nid_state.clone(), Some(val.to_string())), w, a);
                                }
                            },
                            pal,
                        ))
                    })
                    .child({
                        let editor_state = vst3_editor_button_state_for(model, node, locale);
                        let on_open_gui = self.actions.on_open_vst3_editor.clone();
                        let on_close_gui = self.actions.on_close_vst3_editor.clone();
                        let nid_open = node.id.clone();
                        let nid_close = node.id.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        BohrButton::new(
                                            format!("{}-vst3-open-gui", self.id),
                                            editor_state.label,
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(if editor_state.is_open {
                                            BohrButtonVariant::Secondary
                                        } else {
                                            BohrButtonVariant::Primary
                                        })
                                        .disabled(!editor_state.enabled)
                                        .on_click(move |_, w, a| {
                                            if let Some(cb) = &on_open_gui {
                                                cb(nid_open.clone(), w, a);
                                            }
                                        }),
                                    )
                                    .when(editor_state.is_open, |el| {
                                        el.child(
                                            BohrButton::new(
                                                format!("{}-vst3-close-gui", self.id),
                                                crate::l(locale, "关闭界面", "Close UI"),
                                            )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, w, a| {
                                                if let Some(cb) = &on_close_gui {
                                                    cb(nid_close.clone(), w, a);
                                                }
                                            }),
                                        )
                                    }),
                            )
                            .when_some(editor_state.hint, |el, hint| {
                                el.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(hint),
                                )
                            })
                    })
                    .child(self.render_vst3_parameters(node, pal, locale));
            }
            DspNodeKind::Equalizer => {
                let on_jump_eq = self.actions.on_select_tab.clone();
                container = container.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.0)).text_color(muted).child(if locale.is_en() {
                            format!(
                                "{} bands configured ({} mode)",
                                model.eq_bands.len(),
                                match model.eq_mode {
                                    EqMode::Graphic => "Graphic",
                                    EqMode::Parametric => "Parametric",
                                }
                            )
                        } else {
                            format!(
                                "当前已配置 {} 个频段 ({} 模式)",
                                model.eq_bands.len(),
                                match model.eq_mode {
                                    EqMode::Graphic => "图形",
                                    EqMode::Parametric => "参数",
                                }
                            )
                        }))
                        .child(
                            BohrButton::new(
                                format!("{}-jump-eq", self.id),
                                crate::l(locale, "前往均衡器标签", "Open Equalizer tab"),
                            )
                                .variant(BohrButtonVariant::Primary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_jump_eq {
                                        cb(AudioWorkspaceTab::Equalizer, w, a);
                                    }
                                }),
                        ),
                );
            }
        }
        let show_raw = model.open_dropdown.as_deref() == Some("rack-raw");
        let cb = self.actions.on_toggle_dropdown.clone();
        container
            .child(
                BohrButton::new(
                    "rack-raw-params",
                    if show_raw {
                        crate::l(locale, "▾  原始配置 · JSON", "▾  Raw config · JSON")
                    } else {
                        crate::l(locale, "▸  原始配置 · JSON", "▸  Raw config · JSON")
                    },
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &cb {
                        cb((!show_raw).then(|| "rack-raw".into()), w, cx)
                    }
                }),
            )
            .when(show_raw, |el| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(serde_json::Value::Object(node.params.clone()).to_string()),
                )
            })
            .child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .rounded(px(8.0))
                    .bg(rgba(0xb4530922))
                    .border_1()
                    .border_color(rgba(0xf59e0b38))
                    .text_size(px(11.5))
                    .text_color(rgb(0xfbbf24))
                    .child(if model.dirty {
                        crate::l(
                            locale,
                            "未保存更改，当前引擎仍使用上一次确认的效果链。",
                            "Unsaved changes; the engine still uses the last applied chain.",
                        )
                    } else if model.direct_mode
                        || !model.dsp_enabled
                        || !node.enabled
                        || node.bypassed
                    {
                        crate::l(locale, "当前处理器已旁路。", "This processor is bypassed.")
                    } else if node.active {
                        crate::l(locale, "当前处理器已生效。", "This processor is active.")
                    } else {
                        crate::l(locale, "当前处理器尚未激活。", "This processor is inactive.")
                    }),
            )
    }
}
