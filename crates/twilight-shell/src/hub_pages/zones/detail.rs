use super::*;

pub(super) fn render_selected_zone_detail(
    model: &ZonesPageModel,
    z: &ZoneDeviceCard,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let detail = model.zone_details.get(&z.id);
    let queue_total = detail.map_or(0, |d| d.queue_total);
    let other_ungrouped = model
        .zones
        .iter()
        .any(|o| o.id != z.id && o.group_id.is_none());
    let handoff_disabled = z.group_id.is_some() || queue_total == 0 || !other_ungrouped;
    let zid_handoff = z.id.clone();
    let zid_conn = z.id.clone();
    let zid_rem = z.id.clone();
    let b_handoff = actions.clone();
    let b_conn = actions.clone();
    let b_rem = actions.clone();
    let is_bridge = z.id != "local";

    let fallback_path = ZoneSignalPathModel {
        zone_id: z.id.clone(),
        owner_name: z.name.clone(),
        verdict_label: if z.connected {
            l(locale, "等待播放", "Waiting for Playback").to_string()
        } else {
            l(locale, "未配对输出桥", "No Bridge Paired").to_string()
        },
        verdict_tone: if z.connected {
            ZoneSignalToneKind::Idle
        } else {
            ZoneSignalToneKind::Fault
        },
        nodes: vec![
            ZoneSignalNodeModel {
                id: "source".into(),
                stage_id: "core".into(),
                stage_label: "Core".into(),
                label: l(locale, "音源解码", "Source Decode").into(),
                value: z
                    .track_title
                    .clone()
                    .unwrap_or_else(|| l(locale, "空闲待播", "Idle").into()),
                tone: if z.track_title.is_some() {
                    ZoneSignalToneKind::Exact
                } else {
                    ZoneSignalToneKind::Idle
                },
                detail: vec![l(
                    locale,
                    "实时信号链追踪就绪",
                    "Live signal path tracking ready",
                )
                .into()],
            },
            ZoneSignalNodeModel {
                id: "output".into(),
                stage_id: "output".into(),
                stage_label: l(locale, "输出设备", "Output Device").into(),
                label: z.kind.label_for(locale).into(),
                value: z
                    .telemetry
                    .as_ref()
                    .map(|t| format!("{} · {} kHz / {} ch", t.wire_format, t.sample_rate_hz / 1000, t.channels))
                    .unwrap_or_else(|| "48.0 kHz / 2 ch".into()),
                tone: if z.connected {
                    ZoneSignalToneKind::Exact
                } else {
                    ZoneSignalToneKind::Fault
                },
                detail: vec![l(
                    locale,
                    "输出终端状态由驱动与输出桥实时回报",
                    "Output status reported live by audio driver and bridge",
                )
                .into()],
            },
        ],
    };
    let signal_path = detail
        .and_then(|d| d.signal_path.as_ref())
        .unwrap_or(&fallback_path);
    let dsp = detail.map(|d| d.dsp.clone()).unwrap_or_default();
    let queue_items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue_index = detail.and_then(|d| d.queue_index);

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pt(px(6.0))
        .child(
            div()
                .flex()
                .flex_wrap()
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
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(z.name.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                            format!(
                                "{} · {}",
                                z.peer_name
                                    .as_deref()
                                    .map(|p| format!("{} · {p}", l(locale, "输出桥", "Bridge")))
                                    .unwrap_or_else(|| z.kind.label_for(locale).to_string()),
                                if z.playing {
                                    l(locale, "播放中", "Playing")
                                } else if z.connected {
                                    l(locale, "已暂停", "Paused")
                                } else {
                                    l(locale, "离线 / 未连接", "Offline / Disconnected")
                                }
                            ),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(zone_audit(
                            "zone-handoff-btn",
                            BohrButton::new(
                                "zone-handoff-action",
                                l(locale, "↗ 接力到...", "↗ Hand Off..."),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .disabled(handoff_disabled)
                                .on_click(move |_, _, _| {
                                    b_handoff.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Handoff(zid_handoff.clone()),
                                    ));
                                }),
                        ))
                        .when(is_bridge, |row| {
                            row.child(zone_audit(
                                "zone-connect-open-btn",
                                BohrButton::new(
                                    "zone-connect-open",
                                    if z.peer_name.is_some() {
                                        l(locale, "重新连接", "Reconnect")
                                    } else {
                                        l(locale, "连接输出桥", "Connect Bridge")
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    b_conn.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Connect(zid_conn.clone()),
                                    ));
                                }),
                            ))
                            .child(zone_audit(
                                "zone-remove-open-btn",
                                BohrButton::new(
                                    "zone-remove-open",
                                    l(locale, "移除声区", "Remove Zone"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        b_rem.emit(&ZonesAction::OpenZoneDialog(
                                            ZoneDialogOpen::Remove(zid_rem.clone()),
                                        ));
                                    }),
                            ))
                        }),
                ),
        )
        .child(zone_signal::render(
            signal_path,
            model.selected_signal_node_id.as_deref(),
            false,
            actions,
            locale,
            window, cx,
            pal,
        ))
        .child(
            div().flex().items_stretch()
                .when(window.viewport_size().width.as_f32()-2.*(window.viewport_size().width.as_f32()*0.034).clamp(22.,48.) < 980.,|d|d.flex_col())
                .gap(px(18.0))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.12).child(zone_queue::render(
                    &z.id,
                    false,
                    queue_items,
                    queue_total,
                    queue_index,
                    &model.queue_search_input,
                    model.queue_loading,
                    model.queue_loader_target.as_deref() == Some(z.id.as_str()),
                    z.group_id.is_none(),
                    z.playing,
                    actions,
                    locale,
                    window,
                    cx,
                    pal,
                )))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.88).child(zone_processing::render(
                    &z.id,
                    &z.name,
                    &dsp,
                    z.group_id.is_some(),
                    model.busy,
                    actions,
                    locale,
                    pal,
                ))),
        )
        .into_any_element()
}

pub(super) fn render_selected_group_detail(
    model: &ZonesPageModel,
    grp: &SyncGroupCard,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let gid_dis = grp.id.clone();
    let b_dis = actions.clone();
    let detail = model.group_details.get(&grp.id);let queue_total=detail.map_or(0,|d|d.queue_total);
    let automix_mode = detail.map_or("off", |d| d.automix_mode.as_str());
    let inspected_id = detail
        .and_then(|d| d.inspected_member_id.as_deref())
        .or_else(|| grp.members.first().map(|m| m.zone_id.as_str()))
        .unwrap_or("local");
    let inspected_zone = model.zones.iter().find(|z| z.id == inspected_id);
    let inspected_detail = model.zone_details.get(inspected_id);
    let inspected_dsp = inspected_detail.map(|d| d.dsp.clone()).unwrap_or_default();
    let queue_items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue_index = detail.and_then(|d| d.queue_index);

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pt(px(6.0))
        .child(
            div()
                .flex()
                .flex_wrap()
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
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(grp.name.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                            if locale.is_en() {
                                format!(
                                    "Sync Group · {} zones · {}",
                                    grp.members.len(),
                                    grp.phase.label_for(locale)
                                )
                            } else {
                                format!(
                                    "同步组 · {} 个声区 · {}",
                                    grp.members.len(),
                                    grp.phase.label_for(locale)
                                )
                            },
                        )),
                )
                .child(zone_audit(
                    "zone-dissolve-open-btn",
                    BohrButton::new(
                        "zone-dissolve-open",
                        l(locale, "解除编组…", "Dissolve Group…"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Danger)
                        .on_click(move |_, _, _| {
                            b_dis.emit(&ZonesAction::OpenZoneDialog(
                                ZoneDialogOpen::DissolveGroup(gid_dis.clone()),
                            ));
                        }),
                )),
        )
        .child(render_group_alignment_panel(
            grp,
            inspected_id,
            actions,
            locale,
            pal,
        ))
        .child(render_group_automix_panel(
            grp,
            automix_mode,
            model.busy,
            actions,
            locale,
            pal,
        ))
        .when_some(
            detail
                .and_then(|d| d.signal_path.as_ref())
                .or_else(|| inspected_detail.and_then(|d| d.signal_path.as_ref())),
            |col, sp| {
                col.child(zone_signal::render(
                    sp,
                    model.selected_signal_node_id.as_deref(),
                    true,
                    actions,
                    locale,
                    window, cx,
                    pal,
                ))
            },
        )
        .child(
            div().flex().items_stretch()
                .when(window.viewport_size().width.as_f32()-2.*(window.viewport_size().width.as_f32()*0.034).clamp(22.,48.) < 980.,|d|d.flex_col())
                .gap(px(18.0))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.12).child(zone_queue::render(
                    &grp.id,
                    true,
                    queue_items,
                    queue_total,
                    queue_index,
                    &model.queue_search_input,
                    model.queue_loading,
                    model.queue_loader_target.as_deref() == Some(grp.id.as_str()),
                    true,
                    grp.playing,
                    actions,
                    locale,
                    window,
                    cx,
                    pal,
                )))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.88).child(zone_processing::render(
                    inspected_id,
                    inspected_zone.map_or(l(locale, "成员声区", "Member Zone"), |z| z.name.as_str()),
                    &inspected_dsp,
                    true,
                    model.busy,
                    actions,
                    locale,
                    pal,
                ))),
        )
        .into_any_element()
}

fn render_group_alignment_panel(
    grp: &SyncGroupCard,
    inspected_member_id: &str,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let align = compute_sync_alignment_metrics(grp);
    let step_idx: usize = match grp.phase {
        SyncPhaseKind::Idle | SyncPhaseKind::Completed | SyncPhaseKind::Failed => 0,
        SyncPhaseKind::Preparing | SyncPhaseKind::Rebuffering => 1,
        SyncPhaseKind::Armed => 2,
        SyncPhaseKind::Playing => 3,
    };
    let steps = [
        l(locale, "暂停待播", "Paused"),
        l(locale, "缓冲准备", "Pre-buffering"),
        l(locale, "定时对齐", "Timed Sync"),
        l(locale, "同步播放", "Sync Playing"),
    ];
    let range_ms = grp.range_ms.unwrap_or(0.0);

    hub_card(pal)
        .border_color(pal.primary_line)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "同步对齐", "Sync Alignment")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "所有成员在同一时刻起播，持续测量彼此的偏差与观测不确定度",
                                    "All members start on the exact same schedule while continuously measuring skew and uncertainty",
                                )),
                        ),
                )
                .child(hub_badge(
                    if align.measured {
                        if locale.is_en() {
                            format!(
                                "Skew {:.2} ms · Range ±{:.2} ms · Tol {:.1} ms",
                                align.skew_ms, range_ms, grp.tolerance_ms
                            )
                        } else {
                            format!(
                                "偏差 {:.2} ms · 观测范围 ±{:.2} ms · 容差 {:.1} ms",
                                align.skew_ms, range_ms, grp.tolerance_ms
                            )
                        }
                    } else if locale.is_en() {
                        format!("Tolerance {:.1} ms · Waiting for playback", grp.tolerance_ms)
                    } else {
                        format!("容差 {:.1} ms · 等待起播测量", grp.tolerance_ms)
                    },
                    if align.aligned || !align.measured {
                        HubBadgeTone::Success
                    } else {
                        HubBadgeTone::Warning
                    },
                    pal,
                )),
        )
        .child(
            div().flex().flex_row().gap(px(8.0)).children(
                steps.into_iter().enumerate().map(|(idx, label)| {
                    let done = idx < step_idx;
                    let active = idx == step_idx;
                    div()
                        .flex_1()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(pal.radius_sm)
                        .bg(if active {
                            pal.primary_soft
                        } else if done {
                            pal.subtle_bg
                        } else {
                            rgba(0xffffff08).into()
                        })
                        .border_1()
                        .border_color(if active {
                            pal.primary_line
                        } else {
                            pal.card_border
                        })
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active || done {
                            pal.fg
                        } else {
                            pal.fg_muted
                        })
                        .child(format!("{}. {label}", idx + 1))
                }),
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!("Sync skew {:.0}%", align.skew_percent)
                        } else {
                            format!("同步偏移 {:.0}%", align.skew_percent)
                        }),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        ProgressScrubBar::new("grp-align-skew-rail", align.skew_percent)
                            .disabled(true),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(grp.members.iter().enumerate().map(|(mi, m)| {
                    let picked = m.zone_id == inspected_member_id;
                    let gid_pick = grp.id.clone();
                    let mid_pick = m.zone_id.clone();
                    let zid_trim = m.zone_id.clone();
                    let b_pick = actions.clone();
                    let b_trim = actions.clone();
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .p(px(10.0))
                        .rounded(pal.radius_md)
                        .bg(if picked {
                            pal.primary_soft
                        } else {
                            pal.subtle_bg
                        })
                        .border_1()
                        .border_color(if picked {
                            pal.primary_line
                        } else {
                            pal.card_border
                        })
                        .child(zone_audit(
                            format!("grp-member-inspect-{mi}"),
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "grp-member-btn-{mi}"
                                ))))
                                .flex()
                                .flex_col()
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_pick.emit(&ZonesAction::InspectGroupMember {
                                        group_id: gid_pick.clone(),
                                        member_id: mid_pick.clone(),
                                    });
                                })
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .child(m.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                    if locale.is_en() {
                                        format!(
                                            "{} · Delay {} · DSP {:.1} ms",
                                            m.output_label,
                                            format_downstream_delay_for(
                                                m.downstream_delay_ms.round() as u16,
                                                locale
                                            ),
                                            m.dsp_delay_ms.unwrap_or(0.0)
                                        )
                                    } else {
                                        format!(
                                            "{} · 下游延迟 {} · DSP {:.1} ms",
                                            m.output_label,
                                            format_downstream_delay_for(
                                                m.downstream_delay_ms.round() as u16,
                                                locale
                                            ),
                                            m.dsp_delay_ms.unwrap_or(0.0)
                                        )
                                    },
                                )),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(pal.fg_muted)
                                        .child(if locale.is_en() {
                                            format!("Trim {:+.1} dB", m.volume_trim)
                                        } else {
                                            format!("成员微调 {:+.1} dB", m.volume_trim)
                                        }),
                                )
                                .child(
                                    div().w(px(150.0)).child(zone_audit(
                                        format!("grp-trim-{mi}"),
                                        BohrSlider::new(
                                            format!("grp-trim-sl-{mi}"),
                                            f64::from(m.volume_trim),
                                            -12.0,
                                            12.0,
                                        )
                                        .step(0.5)
                                        .on_change(move |v, _, _, _| {
                                            b_trim.emit(&ZonesAction::SetZoneVolumeTrim {
                                                zone_id: zid_trim.clone(),
                                                trim: v as f32,
                                            });
                                        }),
                                    )),
                                ),
                        )
                })),
        )
        .when_some(grp.error.clone(), |this, err| {
            this.child(hub_banner(err, true, pal))
        })
        .into_any_element()
}

fn render_group_automix_panel(
    grp: &SyncGroupCard,
    current_mode: &str,
    busy: bool,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let modes = [
        (
            "off",
            l(locale, "关闭", "Off"),
            l(locale, "按原曲顺序衔接", "Play tracks in order"),
        ),
        (
            "natural",
            l(locale, "自然", "Natural"),
            l(
                locale,
                "柔和衔接，保留歌曲节奏",
                "Smooth crossfade preserving song tempo",
            ),
        ),
        (
            "dj",
            "DJ",
            l(
                locale,
                "节拍对齐与混音过渡",
                "Beat-matched mix transitions",
            ),
        ),
    ];
    hub_card(pal)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "同步组 AutoMix", "Sync Group AutoMix")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "全组采用同一过渡，成员一起切换；更改后全组暂停",
                                    "Shares the same transition across members; changing pauses the group",
                                )),
                        ),
                )
                .child(hub_badge(
                    if current_mode == "off" {
                        l(locale, "已关闭", "Off")
                    } else if !grp.playing {
                        l(locale, "暂停待播", "Paused")
                    } else {
                        match grp.mix_state.as_str() {
                            "mixing" => l(locale, "正在过渡", "Mixing"),
                            "ready" => l(locale, "已就绪", "Ready"),
                            "degraded" => l(locale, "普通衔接", "Standard Fade"),
                            "off" => l(locale, "等待下一曲", "Waiting"),
                            _ => l(locale, "正在准备", "Preparing"),
                        }
                    },
                    if current_mode == "off" {
                        HubBadgeTone::Neutral
                    } else {
                        HubBadgeTone::Accent
                    },
                    pal,
                )),
        )
        .when(grp.playing&&grp.mix_state=="degraded"&&!grp.mix_reason.is_empty(),|panel|panel.child(div().text_size(px(12.)).text_color(pal.fg_muted).child(format!("{} · {}",l(locale,"普通衔接","Standard Fade"),grp.mix_reason))))
        .child(
            div()
                .grid()
                .grid_cols(3)
                .gap(px(10.0))
                .children(modes.into_iter().map(|(mode_key, label, hint)| {
                    let active = current_mode == mode_key;
                    let gid = grp.id.clone();
                    let mk = mode_key.to_string();
                    let bus = actions.clone();
                    zone_audit(
                        format!("grp-automix-{mode_key}"),
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "grp-automix-btn-{mode_key}"
                            ))))
                            .p(px(12.0))
                            .rounded(pal.radius_md)
                            .bg(if active {
                                pal.primary_soft
                            } else {
                                pal.subtle_bg
                            })
                            .border_1()
                            .border_color(if active {
                                pal.primary_line
                            } else {
                                pal.card_border
                            })
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_click(move |_, _, _| {
                                if !busy && !active {
                                    bus.emit(&ZonesAction::SetGroupAutoMixMode {
                                        group_id: gid.clone(),
                                        mode: mk.clone(),
                                    });
                                }
                            })
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(hint),
                            ),
                    )
                })),
        )
        .into_any_element()
}
