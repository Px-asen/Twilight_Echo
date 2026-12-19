use super::*;

impl DialogsHostView {
    pub(super) fn render_zone_handoff(&self, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let source = z.effective_target_zone();
        let source_id = source.map_or("", |item| item.id.as_str());
        let source_name = source
            .map(|item| item.name.as_str())
            .unwrap_or_else(|| l(locale, "源声区", "Source Zone"));
        let target = z
            .handoff_target_id
            .as_deref()
            .and_then(|tid| z.find_zone(tid));
        let target_total = target.map_or(0, |item| item.queue_total);
        let needs_replace = target.is_some() && handoff_needs_replace(target_total);
        let resume_issue = target
            .and_then(|t| handoff_resume_issue_for(&t.id, t.connected, t.peer_configured, locale));
        let validation = z.validate_handoff_for(locale);

        let route_preview = div()
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(source_name.to_string()),
                    )
                    .child(
                        div().text_size(px(11.5)).text_color(p.neutral_500).child(
                            source
                                .and_then(|s| s.track_title.clone())
                                .unwrap_or_else(|| {
                                    l(locale, "队列为空", "Queue is empty").to_string()
                                }),
                        ),
                    ),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.primary)
                    .child("→"),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(target.map_or_else(
                                || l(locale, "选择目标声区", "Select Target Zone").to_string(),
                                |t| t.name.clone(),
                            )),
                    )
                    .child(div().text_size(px(11.5)).text_color(p.neutral_500).child(
                        target.map_or_else(
                            || l(locale, "未选择", "Not selected").to_string(),
                            |t| {
                                if t.output_label.is_empty() {
                                    t.peer_name.clone().unwrap_or_else(|| {
                                        l(locale, "输出目标", "Output Target").to_string()
                                    })
                                } else {
                                    t.output_label.clone()
                                }
                            },
                        ),
                    )),
            );

        let targets: Vec<_> = z.zones.iter().filter(|item| item.id != source_id).collect();
        let targets_list = if targets.is_empty() {
            div()
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(p.subtle_bg)
                .text_size(px(12.0))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "还没有其他声区。新建一个声区并连接输出桥后，就可以把音乐接力过去。",
                    "No other zones yet. Create a new zone and pair a bridge to hand off playback.",
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(targets.into_iter().enumerate().map(|(i, item)| {
                    let issue = handoff_target_issue_for(item.group_id.as_deref(), locale);
                    let selected = z.handoff_target_id.as_deref() == Some(item.id.as_str());
                    let zid = item.id.clone();
                    let zid_act = item.id.clone();
                    div()
                        .id(SharedString::from(format!("zone-modal-handoff-target-{i}")))
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(if selected {
                            p.primary.opacity(0.12)
                        } else {
                            p.subtle_bg
                        })
                        .border_1()
                        .border_color(if selected { p.primary } else { p.card_border })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .when(issue.is_some(), |d| d.opacity(0.55))
                        .when(issue.is_none(), |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.model.zone_modal.handoff_target_id = Some(zid.clone());
                                    this.model.zone_modal.replace_confirmed = false;
                                    this.model.zone_modal.error.clear();
                                    cx.notify();
                                    this.actions.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::SelectHandoffTarget(zid_act.clone()),
                                    ));
                                }))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(item.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(
                                    if locale.is_en() {
                                        format!(
                                            "{} · {} tracks",
                                            item.peer_name.as_deref().unwrap_or("Zone"),
                                            item.queue_total
                                        )
                                    } else {
                                        format!(
                                            "{} · {} 首队列",
                                            item.peer_name.as_deref().unwrap_or("声区"),
                                            item.queue_total
                                        )
                                    },
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(if selected { p.primary } else { p.neutral_500 })
                                .child(if selected {
                                    l(locale, "已选", "Selected")
                                } else if item.group_id.is_some() {
                                    l(locale, "已加入同步组", "In Sync Group")
                                } else if item.connected {
                                    l(locale, "就绪", "Ready")
                                } else {
                                    l(locale, "离线", "Offline")
                                }),
                        )
                }))
        };

        let mut col = div()
            .id("zone-modal-handoff-scroll")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(420.0))
            .overflow_y_scroll()
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if locale.is_en() {
                        format!(
                            "\"{source_name}\" will pause first, then copy its queue and playback position to the target zone."
                        )
                    } else {
                        format!(
                            "「{source_name}」会先暂停，再把队列和播放位置复制到目标声区。"
                        )
                    }),
            )
            .child(route_preview)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "目标声区", "Target Zone")),
            )
            .child(targets_list);

        if needs_replace {
            let tname = target
                .map(|t| t.name.as_str())
                .unwrap_or_else(|| l(locale, "目标声区", "Target Zone"))
                .to_string();
            let ent_rep = cx.entity().clone();
            let act_rep = self.actions.clone();
            col = col.child(
                div()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(p.subtle_bg)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if locale.is_en() {
                                        format!("Replace \"{tname}\"'s current queue")
                                    } else {
                                        format!("替换「{tname}」当前的队列")
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(if locale.is_en() {
                                        format!(
                                            "\"{tname}\" currently has {target_total} tracks, which will be overwritten after handoff."
                                        )
                                    } else {
                                        format!("「{tname}」现有 {target_total} 首，接力后将被覆盖。")
                                    }),
                            ),
                    )
                    .child(
                        BohrSwitch::new("zone-modal-handoff-replace", z.replace_confirmed).on_toggle(
                            move |next, _, cx| {
                                ent_rep.update(cx, |this, cx| {
                                    this.model.zone_modal.replace_confirmed = next;
                                    cx.notify();
                                });
                                act_rep.dispatch(&DialogsAction::ZoneModal(
                                    ZoneDialogAction::ToggleReplace(next),
                                ));
                            },
                        ),
                    ),
            );
        }

        let ent_res = cx.entity().clone();
        let act_res = self.actions.clone();
        col = col.child(
            div()
                .p(px(10.0))
                .rounded(px(10.0))
                .bg(p.subtle_bg)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(l(
                                    locale,
                                    "接力后继续播放",
                                    "Resume Playback After Handoff",
                                )),
                        )
                        .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(
                            resume_issue.clone().unwrap_or_else(|| {
                                l(
                                    locale,
                                    "在目标声区从同一位置接着播放",
                                    "Continue playing from the same position on the target zone",
                                )
                                .to_string()
                            }),
                        )),
                )
                .child(
                    BohrSwitch::new(
                        "zone-modal-handoff-resume",
                        z.resume_playback && resume_issue.is_none(),
                    )
                    .disabled(resume_issue.is_some())
                    .on_toggle(move |next, _, cx| {
                        ent_res.update(cx, |this, cx| {
                            this.model.zone_modal.resume_playback = next;
                            cx.notify();
                        });
                        act_res.dispatch(&DialogsAction::ZoneModal(
                            ZoneDialogAction::ToggleResume(next),
                        ));
                    }),
                ),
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

    pub(super) fn render_zone_remove(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let zone = z.effective_target_zone();
        let zone_id = zone.map_or(z.target_zone_id.as_str(), |item| item.id.as_str());
        let zone_name = zone
            .map(|item| item.name.as_str())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                (!self.model.selected_zone_name.trim().is_empty())
                    .then_some(self.model.selected_zone_name.trim())
            })
            .unwrap_or_else(|| l(locale, "声区", "Zone"));
        let group_id = zone.and_then(|item| item.group_id.as_deref());
        let blocked = zone_remove_blocked_reason_for(zone_id, group_id, locale);
        let queued = zone.map_or(0, |item| item.queue_total);

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().text_size(px(12.5)).text_color(p.neutral_500).child(l(
                locale,
                "停止该声区并断开它的输出桥。",
                "Stops this zone and disconnects its output bridge.",
            )))
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(zone_name.to_string()),
                    )
                    .child(
                        div().text_size(px(12.0)).text_color(p.neutral_500).child(
                            zone.and_then(|item| item.peer_name.clone())
                                .map(|peer| {
                                    if locale.is_en() {
                                        format!("Bridge · {peer}")
                                    } else {
                                        format!("输出桥 · {peer}")
                                    }
                                })
                                .unwrap_or_else(|| {
                                    l(locale, "未配对输出桥", "Bridge Unpaired").to_string()
                                }),
                        ),
                    ),
            );
        if let Some(msg) = blocked {
            col = col.child(self.render_banner(msg, true, &p));
        } else if queued > 0 {
            col = col.child(self.render_banner(
                if locale.is_en() {
                    format!(
                        "{queued} track(s) in \"{zone_name}\"'s queue will not be kept; hand off to another zone first if you want to keep listening."
                    )
                } else {
                    format!(
                        "「{zone_name}」队列里的 {queued} 首不会保留；想接着听，先把它接力到另一个声区。"
                    )
                },
                false,
                &p,
            ));
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }
}
