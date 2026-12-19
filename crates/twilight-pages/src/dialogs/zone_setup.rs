use super::*;

impl DialogsHostView {
    pub(super) fn render_zone_create(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let count = z.zones.len();
        let blocked = zone_create_blocked_reason_for(count, ZONE_MAX_LIMIT, locale);
        let taken: Vec<String> = z.zones.iter().map(|item| item.name.clone()).collect();
        let name_issue = validate_zone_name_for(&self.model.selected_zone_name, &taken, locale);
        let show_name_err = if z.attempted || !self.model.selected_zone_name.trim().is_empty() {
            name_issue
        } else {
            None
        };
        let preview = parse_bridge_invitation_preview_for(&z.invitation_input, locale);
        let suggestions: Vec<&str> = zone_name_suggestions_for(locale)
            .iter()
            .copied()
            .filter(|s| !taken.iter().any(|t| t.trim() == *s))
            .collect();

        let reveal_state = window.use_keyed_state("zone-dlg-create-inv-reveal", cx, |_, _| false);
        let revealed = *reveal_state.read(cx);

        let f_name = persistent_focus("zone-modal-create-name", window, cx);
        let f_inv = persistent_focus("zone-modal-create-inv", window, cx);
        let ent_name = cx.entity().clone();
        let ent_inv = cx.entity().clone();
        let act_name = self.actions.clone();
        let act_inv = self.actions.clone();

        let capacity_bar = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .children((1..=ZONE_MAX_LIMIT).map(|slot| {
                        let bg = if slot <= count {
                            p.primary
                        } else if blocked.is_none() && slot == count + 1 {
                            p.primary.opacity(0.28)
                        } else {
                            p.subtle_bg
                        };
                        div().flex_1().h(px(6.0)).rounded_full().bg(bg)
                    })),
            )
            .child(div().text_size(px(12.0)).text_color(p.neutral_500).child(
                if blocked.is_some() {
                    if locale.is_en() {
                        format!("{count} zones created (max {ZONE_MAX_LIMIT})")
                    } else {
                        format!("已有 {count} 个声区，最多 {ZONE_MAX_LIMIT} 个")
                    }
                } else if locale.is_en() {
                    format!("Zone {} of {ZONE_MAX_LIMIT}", count + 1)
                } else {
                    format!("这是第 {} 个声区，最多 {ZONE_MAX_LIMIT} 个", count + 1)
                },
            ));

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "每个声区有自己的队列、音量与处理，可以和其他声区同时播放不同的音乐。",
                        "Each zone has its own queue, volume, and DSP, and can play different music simultaneously with other zones.",
                    )),
            )
            .child(capacity_bar);

        if let Some(msg) = blocked.clone() {
            col = col.child(self.render_banner(msg, true, &p));
        }

        let mut name_sec = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "名称", "Name")),
            )
            .child(
                BohrInput::new("dlg-text-input", self.model.selected_zone_name.clone())
                    .placeholder(if locale.is_en() {
                        format!("e.g. {}", suggestions.first().copied().unwrap_or("Study"))
                    } else {
                        format!("例如：{}", suggestions.first().copied().unwrap_or("书房"))
                    })
                    .max_length(ZONE_NAME_MAX_CHARS)
                    .disabled(blocked.is_some() || z.busy)
                    .track_focus(f_name)
                    .on_change(move |v, _, cx| {
                        let v1 = v.clone();
                        ent_name.update(cx, |this, cx| {
                            this.model.selected_zone_name = v1;
                            this.model.zone_modal.error.clear();
                            cx.notify();
                        });
                        act_name.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::ZoneCreate,
                            value: v.clone(),
                        });
                        act_name
                            .dispatch(&DialogsAction::ZoneModal(ZoneDialogAction::UpdateName(v)));
                    }),
            );
        if let Some(err) = show_name_err {
            name_sec = name_sec.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
        }
        if !suggestions.is_empty() {
            name_sec = name_sec.child(div().flex().flex_wrap().gap(px(6.0)).children(
                suggestions.iter().enumerate().map(|(i, sug)| {
                    let label = (*sug).to_string();
                    let picked = self.model.selected_zone_name.trim() == *sug;
                    BohrButton::new(format!("zone-modal-chip-{i}"), label.clone())
                        .size(BohrButtonSize::Sm)
                        .variant(if picked {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .disabled(blocked.is_some() || z.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.model.selected_zone_name = label.clone();
                            this.model.zone_modal.error.clear();
                            cx.notify();
                            this.actions.dispatch(&DialogsAction::SetInputText {
                                dialog: DialogKind::ZoneCreate,
                                value: label.clone(),
                            });
                            this.actions.dispatch(&DialogsAction::ZoneModal(
                                ZoneDialogAction::PickSuggestion(label.clone()),
                            ));
                        }))
                }),
            ));
        }
        col = col.child(name_sec);

        let rev_toggle = reveal_state.clone();
        let mut inv_sec = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(
                        locale,
                        "输出桥邀请（可选）",
                        "Bridge Invitation (Optional)",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div().flex_1().child(
                            BohrInput::new("zone-modal-create-inv", z.invitation_input.clone())
                                .placeholder("twilight-bridge://host:port?token=...&fp=...")
                                .max_length(2048)
                                .masked(!revealed)
                                .disabled(blocked.is_some() || z.busy)
                                .track_focus(f_inv)
                                .on_change(move |v, _, cx| {
                                    let v1 = v.clone();
                                    ent_inv.update(cx, |this, cx| {
                                        this.model.zone_modal.invitation_input = v1;
                                        this.model.zone_modal.error.clear();
                                        cx.notify();
                                    });
                                    act_inv.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::UpdateInvitation(v),
                                    ));
                                }),
                        ),
                    )
                    .child(
                        BohrButton::new(
                            "zone-modal-create-inv-toggle",
                            if revealed {
                                l(locale, "隐藏", "Hide")
                            } else {
                                l(locale, "显示", "Show")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, w, cx| {
                            rev_toggle.update(cx, |v, _| *v = !*v);
                            w.refresh();
                        }),
                    ),
            );
        if preview.valid {
            inv_sec = inv_sec.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(p.subtle_bg)
                    .text_size(px(11.5))
                    .text_color(p.fg)
                    .child(if locale.is_en() {
                        format!(
                            "Valid invitation · {} · Fingerprint {}",
                            preview.host_port.as_deref().unwrap_or(""),
                            preview.short_fingerprint.as_deref().unwrap_or("")
                        )
                    } else {
                        format!(
                            "邀请有效 · {} · 证书指纹 {}",
                            preview.host_port.as_deref().unwrap_or(""),
                            preview.short_fingerprint.as_deref().unwrap_or("")
                        )
                    }),
            );
        } else if let Some(err) = preview.error {
            inv_sec = inv_sec.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
        } else {
            inv_sec = inv_sec.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "新声区在连接输出桥之前保持安静，不会借用本机扬声器。",
                        "New zones stay silent until paired with a bridge and will not borrow this device's speakers.",
                    )),
            );
        }
        col = col.child(inv_sec);

        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    pub(super) fn render_zone_connect(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let blocked = zone_connect_blocked_reason_for(zone_id, locale);
        let reconnect = zone.and_then(|item| item.peer_name.as_ref()).is_some();
        let replacing = zone
            .filter(|item| item.connected)
            .and_then(|item| item.peer_name.clone());
        let preview = parse_bridge_invitation_preview_for(&z.invitation_input, locale);

        let reveal_state = window.use_keyed_state("zone-dlg-connect-inv-reveal", cx, |_, _| false);
        let revealed = *reveal_state.read(cx);
        let f_inv = persistent_focus("zone-modal-connect-inv", window, cx);
        let ent_inv = cx.entity().clone();
        let act_inv = self.actions.clone();

        let status_label = if zone.is_some_and(|item| item.connected) {
            l(locale, "已连接", "Connected")
        } else if reconnect {
            l(locale, "离线", "Offline")
        } else {
            l(locale, "未配对输出桥", "Bridge Unpaired")
        };

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if locale.is_en() {
                        format!(
                            "Paste the invitation copied from the output PC so \"{zone_name}\" plays through it. The queue stays paused after connecting."
                        )
                    } else {
                        format!(
                            "粘贴输出电脑上复制的邀请，「{zone_name}」会通过那台电脑发声。连接后队列保持暂停。"
                        )
                    }),
            )
            .child(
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
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(zone_name.to_string()),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(p.primary.opacity(0.12))
                            .text_size(px(11.0))
                            .text_color(p.primary)
                            .child(status_label),
                    ),
            );

        if let Some(msg) = blocked {
            col = col.child(self.render_banner(msg, true, &p));
        } else {
            let rev_toggle = reveal_state.clone();
            col = col
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.neutral_500)
                        .child(l(
                            locale,
                            "1. 在输出电脑开启「允许此电脑作为输出桥」并复制邀请  2. 粘贴至下方连接",
                            "1. Enable \"Allow this PC as Output Bridge\" on the output device and copy the invitation  2. Paste below to connect",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().child(
                                BohrInput::new("dlg-text-input", z.invitation_input.clone())
                                    .placeholder("twilight-bridge://host:port?token=...&fp=...")
                                    .max_length(2048)
                                    .masked(!revealed)
                                    .disabled(z.busy)
                                    .track_focus(f_inv)
                                    .on_change(move |v, _, cx| {
                                        let v1 = v.clone();
                                        ent_inv.update(cx, |this, cx| {
                                            this.model.zone_modal.invitation_input = v1;
                                            this.model.zone_modal.error.clear();
                                            cx.notify();
                                        });
                                        act_inv.dispatch(&DialogsAction::ZoneModal(
                                            ZoneDialogAction::UpdateInvitation(v),
                                        ));
                                    }),
                            ),
                        )
                        .child(
                            BohrButton::new(
                                "zone-modal-connect-inv-toggle",
                                if revealed {
                                    l(locale, "隐藏", "Hide")
                                } else {
                                    l(locale, "显示", "Show")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, w, cx| {
                                rev_toggle.update(cx, |v, _| *v = !*v);
                                w.refresh();
                            }),
                        ),
                );
            if preview.valid {
                col = col.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(p.subtle_bg)
                        .text_size(px(11.5))
                        .text_color(p.fg)
                        .child(if locale.is_en() {
                            format!(
                                "Target {} · Fingerprint {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        } else {
                            format!(
                                "目标地址 {} · 证书指纹 {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        }),
                );
            } else if let Some(err) = preview.error.or_else(|| {
                (z.attempted && z.invitation_input.trim().is_empty())
                    .then(|| invalid_bridge_invitation_msg(locale).to_string())
            }) {
                col = col.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
            }
            if let Some(peer) = replacing {
                col = col.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.neutral_500)
                        .child(if locale.is_en() {
                            format!(
                                "\"{zone_name}\" is currently connected to \"{peer}\"; connecting with a new invitation will replace it."
                            )
                        } else {
                            format!(
                                "「{zone_name}」现在连接着「{peer}」；用新的邀请连接会替换它。"
                            )
                        }),
                );
            }
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }
}
