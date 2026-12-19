use super::*;

impl AudioWorkspaceView {
    pub(super) fn render_scene_rules_inspector(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let model = &self.model;
        let Some(scene) = model.scenes.iter().find(|s| s.id == model.selected_scene_id) else {
            return div().child(section_heading(
                crate::l(locale, "场景规则", "Scene Rules"),
                crate::l(locale, "未选中场景", "No scene selected"),
                pal,
            ));
        };
        let sid = scene.id.clone();
        let rules = &scene.rules;
        let on_scene = self.actions.on_scene_op.clone();
        let on_tog_drop = self.actions.on_toggle_dropdown.clone();

        let scene_display_name = if locale.is_en() && scene.name == "默认桌面声学场景" {
            "Default Acoustic Scene"
        } else {
            scene.name.as_str()
        };
        let mut container = div().flex().flex_col().gap(px(12.0));
        container = container
            .child(section_heading(
                if locale.is_en() {
                    format!("Auto-Match Rules · {scene_display_name}")
                } else {
                    format!("场景自动匹配规则 · {scene_display_name}")
                },
                crate::l(
                    locale,
                    "当满足以下条件且未被其他场景固定时，按优先级自动应用本场景",
                    "Automatically activates by priority when conditions match and no other scene is pinned",
                ),
                pal,
            ))
            .child(labeled_switch_row(
                format!("{}-sr-enabled", self.id),
                crate::l(locale, "参与自动场景匹配", "Include in auto-matching"),
                crate::l(
                    locale,
                    "关闭后此场景仅能通过手动切换或固定生效",
                    "When off, this scene can only be activated manually or by pinning",
                ),
                scene.enabled,
                false,
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            cb(DspSceneOp::ToggleEnabled(sid.clone(), v), w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-sr-prio", self.id),
                crate::l(locale, "场景匹配优先级", "Scene priority"),
                "",
                scene.priority as f64,
                -10.0,
                100.0,
                1.0,
                false,
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            cb(DspSceneOp::SetPriority(sid.clone(), v.round() as i32), w, a);
                        }
                    }
                },
                pal,
            ))
            .child({
                let cb = on_scene.clone();
                let sid = sid.clone();
                let base = rules.clone();
                let dev_val = rules.effective_device_ids().join(", ");
                let input_cb_base = base.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "输出设备匹配 (deviceIds)",
                                "Output device match (deviceIds)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "多个设备 ID 请用英文逗号分隔，留空表示任意设备",
                                "Separate multiple device IDs with commas; leave blank for any device",
                            )),
                    )
                    .child(
                        BohrInput::new(format!("{}-sr-devices", self.id), dev_val)
                            .placeholder(crate::l(
                                locale,
                                "例如: wasapi-main, usb-dac-1",
                                "e.g. wasapi-main, usb-dac-1",
                            ))
                            .on_change({
                                let cb = cb.clone();
                                let sid = sid.clone();
                                move |v, w, a| {
                                    if let Some(cb) = &cb {
                                        let mut next = input_cb_base.clone();
                                        let ids: Vec<String> = v
                                            .split(',')
                                            .map(|s| s.trim().to_string())
                                            .filter(|s| !s.is_empty())
                                            .collect();
                                        next.device_match = ids.first().cloned();
                                        next.device_ids = ids;
                                        cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                    }
                                }
                            }),
                    )
            })
            .child({
                let selected = rules.effective_backends();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-backend-any", self.id),
                        crate::l(locale, "任意后端", "Any backend"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.backends.clear();
                                    next.backend_match = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [
                    ("wasapi", "WASAPI"),
                    ("asio", "ASIO"),
                    (
                        "wasapi-exclusive",
                        crate::l(locale, "WASAPI 独占", "WASAPI Exclusive"),
                    ),
                ] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-backend-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_backends();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.backend_match = list.first().cloned();
                                    next.backends = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "输出后端匹配 (可多选)",
                                "Output backend match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "限定仅在特定音频驱动架构下激活，支持多后端同时勾选",
                                "Restrict activation to specific audio driver backends",
                            )),
                    )
                    .child(chips)
            })
            .child({
                let selected = rules.effective_channel_layouts();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-layout-any", self.id),
                        crate::l(locale, "任意声道", "Any layout"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.channel_layouts.clear();
                                    next.layout_match = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [("mono", "Mono"), ("stereo", "Stereo"), ("5.1", "5.1"), ("7.1", "7.1")] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-layout-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_channel_layouts();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.layout_match = list.first().cloned();
                                    next.channel_layouts = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "声道布局匹配 (可多选)",
                                "Channel layout match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "按曲目输入声道数量自动切换场景",
                                "Switch scene based on track input channel layout",
                            )),
                    )
                    .child(chips)
            })
            .child({
                let selected = rules.effective_source_kinds();
                let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
                chips = chips.child(
                    BohrButton::new(
                        format!("{}-sr-kind-any", self.id),
                        crate::l(locale, "任意格式", "Any format"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(if selected.is_empty() { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                        .on_click({
                            let cb = on_scene.clone();
                            let sid = sid.clone();
                            let base = rules.clone();
                            move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    next.source_kinds.clear();
                                    next.source_kind = None;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }
                        }),
                );
                for (val, label) in [("pcm", "PCM"), ("dsd", "DSD")] {
                    let active = selected.iter().any(|s| s.eq_ignore_ascii_case(val));
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    chips = chips.child(
                        BohrButton::new(format!("{}-sr-kind-{}", self.id, val), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active { BohrButtonVariant::Primary } else { BohrButtonVariant::Secondary })
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    let mut next = base.clone();
                                    let mut list = next.effective_source_kinds();
                                    if let Some(pos) = list.iter().position(|s| s.eq_ignore_ascii_case(val)) {
                                        list.remove(pos);
                                    } else {
                                        list.push(val.to_string());
                                    }
                                    next.source_kind = list.first().cloned();
                                    next.source_kinds = list;
                                    cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(crate::l(
                                locale,
                                "音频信号格式 (可多选)",
                                "Signal format match (multi-select)",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(crate::l(
                                locale,
                                "区分 PCM 与 DSD 直通/转换内容",
                                "Distinguish between PCM and DSD content",
                            )),
                    )
                    .child(chips)
            })
            .child(labeled_select_row(
                format!("{}-sr-minrate", self.id),
                crate::l(locale, "最低采样率", "Minimum sample rate"),
                crate::l(
                    locale,
                    "曲目采样率不低于该阈值时触发",
                    "Matches when track sample rate is at or above this value",
                ),
                rules.min_sample_rate_hz.map(|n| n.to_string()).unwrap_or_default(),
                vec![
                    SelectOption::new("", crate::l(locale, "不限", "No limit")),
                    SelectOption::new("44100", "44.1 kHz"),
                    SelectOption::new("48000", "48 kHz"),
                    SelectOption::new("88200", "88.2 kHz"),
                    SelectOption::new("96000", "96 kHz"),
                    SelectOption::new("192000", "192 kHz"),
                ],
                model.open_dropdown.as_deref() == Some("sr-minrate"),
                false,
                {
                    let on_tog = on_tog_drop.clone();
                    move |open, w, a| {
                        if let Some(cb) = &on_tog {
                            cb(open.then(|| "sr-minrate".into()), w, a);
                        }
                    }
                },
                {
                    let cb = on_scene.clone();
                    let sid = sid.clone();
                    let base = rules.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            let mut next = base.clone();
                            next.min_sample_rate_hz = v.parse().ok();
                            cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                        }
                    }
                },
                pal,
            ))
            .child(labeled_select_row(
                format!("{}-sr-maxrate", self.id),
                crate::l(locale, "最高采样率", "Maximum sample rate"),
                crate::l(
                    locale,
                    "曲目采样率不超过该阈值时触发",
                    "Matches when track sample rate is at or below this value",
                ),
                rules.max_sample_rate_hz.map(|n| n.to_string()).unwrap_or_default(),
                vec![
                    SelectOption::new("", crate::l(locale, "不限", "No limit")),
                    SelectOption::new("48000", "48 kHz"),
                    SelectOption::new("96000", "96 kHz"),
                    SelectOption::new("192000", "192 kHz"),
                    SelectOption::new("384000", "384 kHz"),
                ],
                model.open_dropdown.as_deref() == Some("sr-maxrate"),
                false,
                move |open, w, a| {
                    if let Some(cb) = &on_tog_drop {
                        cb(open.then(|| "sr-maxrate".into()), w, a);
                    }
                },
                {
                    let cb = on_scene;
                    let base = rules.clone();
                    move |v, w, a| {
                        if let Some(cb) = &cb {
                            let mut next = base.clone();
                            next.max_sample_rate_hz = v.parse().ok();
                            cb(DspSceneOp::SetRules(sid.clone(), next), w, a);
                        }
                    }
                },
                pal,
            ));
        container
    }
}
