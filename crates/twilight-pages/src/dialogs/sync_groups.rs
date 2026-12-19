use super::*;

impl DialogsHostView {
    pub(super) fn render_sync_group_composer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let validation = z.validate_composer_for(&self.model.selected_zone_name, locale);
        let selected_names: Vec<&str> = z
            .zones
            .iter()
            .filter(|item| z.selected_member_ids.contains(&item.id))
            .map(|item| item.name.as_str())
            .collect();
        let suggested = default_group_name(&selected_names);
        let effective_source = validation.as_ref().ok().map(|(_, s)| s.as_str());

        let f_name = persistent_focus("zone-modal-comp-name", window, cx);
        let ent_name = cx.entity().clone();
        let act_name = self.actions.clone();

        let member_rows =
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(z.zones.iter().enumerate().map(|(i, item)| {
                    let picked = z.selected_member_ids.contains(&item.id);
                    let (ready, ready_label) = zone_member_readiness_for(
                        &item.id,
                        item.connected,
                        item.peer_configured,
                        item.adaptive_supported,
                        locale,
                    );
                    let delay_ms = z.delays_ms.get(&item.id).copied().unwrap_or(0);
                    let grouped = item.group_id.is_some();
                    let zid_toggle = item.id.clone();
                    let zid_act = item.id.clone();
                    let zid_delay = item.id.clone();
                    let zid_delay_act = item.id.clone();
                    let ent_delay = cx.entity().clone();
                    let act_delay = self.actions.clone();

                    let mut card = div()
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(if picked {
                            p.primary.opacity(0.10)
                        } else {
                            p.subtle_bg
                        })
                        .border_1()
                        .border_color(if picked { p.primary } else { p.card_border })
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("zone-modal-comp-member-{i}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .when(!grouped && !z.busy, |d| {
                                    d.cursor_pointer().on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if this.model.zone_modal.busy {
                                                return;
                                            }
                                            let ids =
                                                &mut this.model.zone_modal.selected_member_ids;
                                            if let Some(pos) =
                                                ids.iter().position(|x| *x == zid_toggle)
                                            {
                                                ids.remove(pos);
                                            } else if ids.len() < ZONE_GROUP_MAX_MEMBERS {
                                                ids.push(zid_toggle.clone());
                                            } else {
                                                return;
                                            }
                                            cx.notify();
                                            this.actions.dispatch(&DialogsAction::ZoneModal(
                                                ZoneDialogAction::ToggleComposerMember(
                                                    zid_act.clone(),
                                                ),
                                            ));
                                        },
                                    ))
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(item.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(if grouped {
                                                    p.neutral_500
                                                } else if ready {
                                                    p.success
                                                } else {
                                                    p.danger
                                                })
                                                .child(if grouped {
                                                    l(locale, "已在同步组中", "In Sync Group")
                                                } else {
                                                    ready_label
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if picked { p.primary } else { p.neutral_500 })
                                        .child(if picked {
                                            l(locale, "已选", "Selected")
                                        } else {
                                            l(locale, "选择", "Select")
                                        }),
                                ),
                        );
                    if picked {
                        card =
                            card.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.neutral_500)
                                            .child(l(locale, "下游延迟", "Downstream Delay")),
                                    )
                                    .child(
                                        div().flex_1().child(
                                            BohrSlider::new(
                                                format!("zone-modal-delay-{i}"),
                                                f64::from(delay_ms),
                                                f64::from(ZONE_DOWNSTREAM_DELAY_MIN_MS),
                                                f64::from(ZONE_DOWNSTREAM_DELAY_MAX_MS),
                                            )
                                            .step(1.0)
                                            .on_change(move |val, _, _, cx| {
                                                let clamped =
                                                    clamp_downstream_delay_ms(val.round() as i32);
                                                let z_id = zid_delay.clone();
                                                ent_delay.update(cx, |this, cx| {
                                                    this.model
                                                        .zone_modal
                                                        .delays_ms
                                                        .insert(z_id, clamped);
                                                    cx.notify();
                                                });
                                                act_delay.dispatch(&DialogsAction::ZoneModal(
                                                    ZoneDialogAction::SetComposerDelay(
                                                        zid_delay_act.clone(),
                                                        clamped,
                                                    ),
                                                ));
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .w(px(if locale.is_en() { 76.0 } else { 56.0 }))
                                            .text_size(px(11.5))
                                            .text_color(p.fg)
                                            .child(format_downstream_delay_for(delay_ms, locale)),
                                    ),
                            );
                    }
                    card
                }));

        let queue_sources = div().flex().flex_col().gap(px(6.0)).children(
            z.zones
                .iter()
                .filter(|item| z.selected_member_ids.contains(&item.id))
                .enumerate()
                .map(|(i, item)| {
                    let chosen = effective_source == Some(item.id.as_str());
                    let zid = item.id.clone();
                    let zid_act = item.id.clone();
                    let q_total = item.queue_total;
                    div()
                        .id(SharedString::from(format!("zone-modal-comp-src-{i}")))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(if chosen {
                            p.primary.opacity(0.12)
                        } else {
                            p.subtle_bg
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .when(q_total == 0, |d| d.opacity(0.5))
                        .when(q_total > 0 && !z.busy, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.model.zone_modal.busy {
                                        return;
                                    }
                                    this.model.zone_modal.source_zone_id = Some(zid.clone());
                                    cx.notify();
                                    this.actions.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::SelectComposerSource(zid_act.clone()),
                                    ));
                                }))
                        })
                        .child(div().text_size(px(12.5)).text_color(p.fg).child(
                            if locale.is_en() {
                                format!("{} · {} tracks", item.name, q_total)
                            } else {
                                format!("{} · {} 首", item.name, q_total)
                            },
                        ))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(if chosen { p.primary } else { p.neutral_500 })
                                .child(if chosen {
                                    l(locale, "采用此队列", "Using Queue")
                                } else {
                                    l(locale, "选用", "Use")
                                }),
                        )
                }),
        );

        let mut col = div()
            .id("zone-modal-composer-scroll")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(420.0))
            .overflow_y_scroll()
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(if locale.is_en() {
                        format!(
                            "Select Members ({} / {ZONE_GROUP_MAX_MEMBERS} selected)",
                            z.selected_member_ids.len()
                        )
                    } else {
                        format!(
                            "选择成员（已选 {} / {ZONE_GROUP_MAX_MEMBERS}）",
                            z.selected_member_ids.len()
                        )
                    }),
            )
            .child(member_rows)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "采用哪份队列", "Queue to Share")),
            )
            .child(queue_sources)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "同步组名称", "Sync Group Name")),
            )
            .child(
                BohrInput::new("dlg-text-input", self.model.selected_zone_name.clone())
                    .placeholder(if suggested.is_empty() {
                        l(locale, "例如：客厅 + 书房", "e.g. Living Room + Study").to_string()
                    } else {
                        suggested
                    })
                    .max_length(ZONE_NAME_MAX_CHARS)
                    .disabled(z.busy)
                    .track_focus(f_name)
                    .on_change(move |v, _, cx| {
                        let v1 = v.clone();
                        ent_name.update(cx, |this, cx| {
                            this.model.selected_zone_name = v1;
                            this.model.zone_modal.error.clear();
                            cx.notify();
                        });
                        act_name.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::SyncGroupComposer,
                            value: v.clone(),
                        });
                        act_name
                            .dispatch(&DialogsAction::ZoneModal(ZoneDialogAction::UpdateName(v)));
                    }),
            );

        if let Err(note) = validation {
            col = col.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.neutral_500)
                    .child(note),
            );
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    pub(super) fn render_sync_group_dissolve(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let group = z.effective_target_group();

        let mut col = div().flex().flex_col().gap(px(12.0)).child(
            div()
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "所有成员停止，回到各自原来的队列并保持暂停，不保留组队列。",
                    "All members stop and return to their original queues paused; the group queue is discarded.",
                )),
        );

        if let Some(grp) = group {
            let mut members = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.neutral_500)
                    .child(l(locale, "成员", "Members")),
            );
            if grp.members.is_empty() {
                for mid in &grp.member_ids {
                    let name = z
                        .find_zone(mid)
                        .map_or_else(|| l(locale, "声区", "Zone"), |item| item.name.as_str());
                    members = members.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(p.subtle_bg)
                            .text_size(px(12.5))
                            .text_color(p.fg)
                            .child(if locale.is_en() {
                                format!("{name} · Return to own queue")
                            } else {
                                format!("{name} · 回到各自队列")
                            }),
                    );
                }
            } else {
                for m in &grp.members {
                    let status = if m.removed {
                        l(locale, "声区已移除", "Zone removed").to_string()
                    } else if let Some(track) = &m.return_track_title
                        && m.return_queue_total > 0
                    {
                        if locale.is_en() {
                            format!(
                                "Return to: {track} · Track {} / {}",
                                m.return_queue_index + 1,
                                m.return_queue_total
                            )
                        } else {
                            format!(
                                "回到：{track} · 第 {} / {} 首",
                                m.return_queue_index + 1,
                                m.return_queue_total
                            )
                        }
                    } else {
                        l(locale, "回到空队列", "Return to empty queue").to_string()
                    };
                    members = members.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(p.subtle_bg)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if m.name.is_empty() {
                                        l(locale, "已移除的声区", "Removed Zone").to_string()
                                    } else {
                                        m.name.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(p.neutral_500)
                                    .child(status),
                            ),
                    );
                }
            }
            col = col.child(members);

            if grp.queue_total > 0 {
                let q_detail = match &grp.current_track_title {
                    Some(t) if !t.is_empty() => {
                        if locale.is_en() {
                            format!("{} tracks · Now: {t}", grp.queue_total)
                        } else {
                            format!("{} 首 · 当前：{t}", grp.queue_total)
                        }
                    }
                    _ => {
                        if locale.is_en() {
                            format!("{} tracks", grp.queue_total)
                        } else {
                            format!("{} 首", grp.queue_total)
                        }
                    }
                };
                col = col.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.subtle_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(l(locale, "组队列", "Group Queue")),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.neutral_500)
                                        .child(q_detail),
                                ),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded_full()
                                .bg(p.danger.opacity(0.12))
                                .text_size(px(11.0))
                                .text_color(p.danger)
                                .child(l(locale, "不保留", "Discarded")),
                        ),
                );
            }
        } else {
            col = col.child(
                self.render_banner(
                    l(
                        locale,
                        "未找到目标同步组信息",
                        "Target sync group not found",
                    )
                    .to_string(),
                    false,
                    &p,
                ),
            );
        }

        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }
}
