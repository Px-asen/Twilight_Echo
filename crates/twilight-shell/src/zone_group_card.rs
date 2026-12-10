//! A shared deck under one cover per group member, as in ZoneGroupFrame.vue.
use super::*;

pub(super) fn render(
    locale: twilight_ui::UiLocale,
    gi: usize,
    grp: &SyncGroupCard,
    selected: bool,
    actions: &ZonesActions,
    pal: &HubPalette,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let n = grp.members.len();
    let motion = zone_visuals::card_motion(&grp.id, selected, pal, window, cx);
    let playable = grp.track_title.is_some()
        && grp
            .members
            .iter()
            .all(|m| m.connected && m.adaptive_supported);
    let mut windows = div().w_full().flex().gap(px(12.));
    for (index, member) in grp.members.iter().enumerate() {
        let mid = member.zone_id.clone();
        let gid = grp.id.clone();
        let bus = actions.clone();
        let mut pane = div()
            .id(SharedString::from(format!("grp-window-{gi}-{mid}")))
            .w_full()
            .h(px(((width - 22. - 12. * n.saturating_sub(1) as f32) / n.max(1) as f32 * 0.75).max(48.)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .relative()
            .rounded(px(12.))
            .bg(pal.subtle_bg)
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                bus.emit(&ZonesAction::InspectGroupMember {
                    group_id: gid.clone(),
                    member_id: mid.clone(),
                });
            });
        if member.connected && grp.track_title.is_some() {
            pane = pane.overflow_hidden().child(zone_visuals::Cover {
                id: format!("{}-{}", grp.id, member.zone_id), source: grp.cover_url.clone(),
                playing: grp.playing, hovered: false,
            });
        } else {
            pane = pane.child(ThemeIcon::new(if member.connected {ThemeIconSlot::PlaybackQueue} else {ThemeIconSlot::NavigationZones}).size(px(23.)).color(pal.fg_muted));
            if !member.connected { pane = pane.child(div().mt(px(5.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(l(locale,"输出桥离线","Bridge Offline"))); }
        }
        let cover = div()
            .relative()
            .w_full()
            .child(pane)
            .when(index + 1 < n, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(-14.))
                        .top(gpui::relative(0.46))
                        .size(px(24.))
                        .rounded_full()
                        .border_1()
                        .border_color(pal.card_border)
                        .bg(pal.card_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(twilight_ui::icons::prime_icon(
                            "link",
                            px(12.),
                            pal.fg_muted,
                        )),
                )
            });
        windows =
            windows.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(cover)
                    .child(
                        div()
                            .px(px(5.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_ellipsis()
                                    .child(member.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(member.output_label.clone()),
                            )
                            .when(member.downstream_delay_ms > 0., |d| {
                                d.child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(
                                    if locale.is_en() {
                                        format!("Downstream delay {:.0} ms", member.downstream_delay_ms)
                                    } else {
                                        format!("下游延迟 {:.0} ms", member.downstream_delay_ms)
                                    },
                                ))
                            }),
                    ),
            );
    }
    let phase = match grp.phase {
        SyncPhaseKind::Playing => HubBadgeTone::Success,
        SyncPhaseKind::Failed => HubBadgeTone::Danger,
        _ => HubBadgeTone::Neutral,
    };
    let mut chips =
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(hub_badge(grp.phase.label_for(locale), phase, pal));
    if let Some(ms) = grp.skew_ms {
        chips = chips.child(hub_badge(
            if locale.is_en() {
                format!("Skew {ms:.2} ms")
            } else {
                format!("偏差 {ms:.2} ms")
            },
            if ms <= grp.tolerance_ms {
                HubBadgeTone::Neutral
            } else {
                HubBadgeTone::Warning
            },
            pal,
        ));
    }
    let head = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .text_ellipsis()
                        .child(grp.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!("Sync Group · {n} zones")
                        } else {
                            format!("同步组 · {n} 个声区")
                        }),
                ),
        )
        .child(chips);
    let track = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .child(
                    grp.track_title
                        .clone()
                        .unwrap_or_else(|| {
                            twilight_ui::l(locale, "组队列为空", "Group queue is empty").into()
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(pal.fg_muted)
                .text_ellipsis()
                .child(
                    grp.track_artist
                        .clone()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| {
                            if grp.track_title.is_some() {
                                twilight_ui::l(locale, "未知艺术家", "Unknown Artist").into()
                            } else {
                                twilight_ui::l(
                                    locale,
                                    "从曲库为整个同步组载入一份队列",
                                    "Load a queue from your library for this sync group",
                                )
                                .into()
                            }
                        }),
                ),
        );
    let mut deck = div().flex_1().min_w_0().flex().flex_col().gap(px(10.));
    { let (pos, duration) = grp.transport_clock.unwrap_or((0.,0.));
        let gid = grp.id.clone();
        let cb = actions.clone();
        deck = deck
            .child(zone_audit(
                format!("grp-seek-{gi}"),
                zone_visuals::Range::new(format!("grp-seek-sl-{gi}"), pos, 0., duration.max(1.)).progress(grp.playing)
                    .step(0.1)
                    .disabled(!playable || duration <= 0.)
                    .on_change(move |p, committed, _, _| {
                        if committed {
                            cb.emit(&ZonesAction::SeekGroup {
                                group_id: gid.clone(),
                                position: p,
                            });
                        }
                    }),
            ))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(10.5))
                    .text_color(pal.fg_muted)
                    .child(format_duration_mmss(pos))
                    .child(if duration>0.{format_duration_mmss(duration)}else{"--:--".into()}),
            );
    }
    let mut transport = div().flex().items_center().gap(px(4.));
    for (key, icon, main) in [
        ("prev", ThemeIconSlot::PlaybackPrevious, false),
        (
            "pp",
            if grp.playing {
                ThemeIconSlot::PlaybackPause
            } else {
                ThemeIconSlot::PlaybackPlay
            },
            true,
        ),
        ("next", ThemeIconSlot::PlaybackNext, false),
    ] {
        let gid = grp.id.clone();
        let bus = actions.clone();
        let enabled = playable || main && grp.playing;
        let button = div()
            .id(SharedString::from(format!("grp-{key}-btn-{gi}")))
            .size(px(if main { 48. } else { 32. }))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .when(main, |v| v.bg(pal.fg))
            .when(!enabled, |v| v.opacity(0.32))
            .when(enabled, |v| v.cursor_pointer())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if enabled {
                    bus.emit(&match key {
                        "prev" => ZonesAction::GroupPrevious(gid.clone()),
                        "next" => ZonesAction::GroupNext(gid.clone()),
                        _ => ZonesAction::ToggleGroupPlayPause(gid.clone()),
                    });
                }
            })
            .child(
                ThemeIcon::new(icon)
                    .size(px(if main { 19. } else { 15. }))
                    .color(if main { pal.card_bg } else { pal.fg_muted }),
            );
        transport = transport.child(zone_audit(format!("grp-{key}-{gi}"), button));
    }
    let gid = grp.id.clone();
    let bus = actions.clone();
    transport = transport
        .child(
            ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                .size(px(13.))
                .color(pal.fg_muted),
        )
        .child(
            div().flex_1().min_w_0().child(zone_audit(
                format!("grp-vol-{gi}"),
                zone_visuals::Range::new(
                    format!("grp-vol-sl-{gi}"),
                    f64::from(grp.volume) * 100.,
                    0.,
                    100.,
                )
                .step(1.)
                .on_change(move |v, _, _, _| {
                    bus.emit(&ZonesAction::SetGroupVolume {
                        group_id: gid.clone(),
                        volume: (v / 100.) as f32,
                    })
                }),
            )),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(pal.fg_muted)
                .child(format!("{:.0}", grp.volume * 100.)),
        );
    let body = div()
        .w_full()
        .flex()
        .gap(px(if width >= 540. { 18. } else { 10. }))
        .when(width >= 540., |v| v.items_end())
        .when(width < 540., |v| v.flex_col())
        .child(track)
        .child(deck.child(transport));
    let mut shared = div()
        .border_t_1()
        .border_color(pal.card_border)
        .pt(px(12.))
        .px(px(6.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(head)
        .child(body);
    if let Some(err) = grp.error.as_ref() {
        shared = shared.child(
            div()
                .text_size(px(12.))
                .text_color(rgb(0xed9685))
                .child(err.clone()),
        );
    }
    for (ix, m) in grp
        .members
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.connected && m.zone_id != "local")
    {
        let cb = actions.clone();
        let id = m.zone_id.clone();
        shared = shared.child(zone_audit(
            format!("grp-reconnect-{gi}-{ix}"),
            BohrButton::new(
                format!("grp-reconnect-btn-{gi}-{ix}"),
                if locale.is_en() {
                    format!("Reconnect · {}", m.name)
                } else {
                    format!("重新连接 · {}", m.name)
                },
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Secondary)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cb.emit(&ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(
                    id.clone(),
                )));
            }),
        ));
    }
    shared = shared.child(
        div()
            .border_t_1()
            .border_color(pal.card_border)
            .pt(px(9.))
            .text_size(px(11.5))
            .text_color(pal.fg_muted)
            .child(grp.format_line.clone().unwrap_or_else(|| "—".into())),
    );
    let cb = actions.clone();
    let gid = grp.id.clone();
    zone_audit(
        format!("zone-group-card-{gi}"),
        div()
            .id(SharedString::from(format!("zone-group-wall-{gi}")))
            .w(px(width))
            .max_w_full()
            .p(px(10.))
            .rounded(px(20.))
            .bg(pal.card_bg)
            .border_1()
            .border_color(motion.border)
            .when(selected, |d| d.shadow(vec![gpui::BoxShadow { inset: false, color: pal.primary, offset: point(px(0.),px(0.)), blur_radius: px(0.), spread_radius: px(1.) }]))
            .on_hover(move |v,w,cx| { motion.hover.update(cx,|s,_|*s=*v);w.refresh(); })
            .flex()
            .flex_col()
            .gap(px(12.))
            .on_click(move |_, _, _| cb.emit(&ZonesAction::SelectGroup(gid.clone())))
            .child(windows)
            .child(shared),
    )
    .into_any_element()
}
