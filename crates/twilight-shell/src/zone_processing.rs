use super::*;

fn edit(id: &str, key: &str, value: bool) -> ZonesAction {
    ZonesAction::UpdateZoneDsp {
        zone_id: id.into(),
        dsp_enabled: (key == "master").then_some(value),
        direct_mode: (key == "direct").then_some(value),
        eq_enabled: (key == "eq").then_some(value),
        eq_preamp_db: None,
        loudnorm_enabled: None,
        crossfeed_enabled: (key == "crossfeed").then_some(value),
        limiter_enabled: None,
    }
}
pub(super) fn render(
    id: &str,
    owner: &str,
    dsp: &ZoneDspModel,
    grouped: bool,
    busy: bool,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let locked = !dsp.dsp_enabled || dsp.direct_mode;
    let title = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight(650.))
                        .child(l(locale, "处理", "Processing")),
                )
                .child(div().text_size(px(12.5)).text_color(pal.fg_muted).child(
                    if locale.is_en() {
                        format!("DSP settings for “{owner}”; each zone is independent")
                    } else {
                        format!("「{owner}」的 DSP 设置，各声区互不影响")
                    },
                )),
        )
        .child(hub_badge(
            if dsp.direct_mode {
                l(locale, "直通", "Direct")
            } else if !dsp.dsp_enabled {
                l(locale, "未处理", "Unprocessed")
            } else {
                l(locale, "处理中", "Processing")
            },
            if dsp.direct_mode {
                HubBadgeTone::Info
            } else if dsp.dsp_enabled {
                HubBadgeTone::Warning
            } else {
                HubBadgeTone::Neutral
            },
            pal,
        ));
    let eq_hint = if locale.is_en() {
        format!(
            "{} EQ · {} bands",
            if dsp.eq_mode == "parametric" {
                "Parametric"
            } else {
                "Graphic"
            },
            dsp.eq_band_count
        )
    } else {
        format!(
            "{}均衡 · {} 段",
            if dsp.eq_mode == "parametric" {
                "参量"
            } else {
                "图示"
            },
            dsp.eq_band_count
        )
    };
    let rows = [
        (
            "master",
            l(locale, "DSP 处理", "DSP Processing"),
            l(
                locale,
                "关闭后不运行任何处理节点",
                "No processing nodes run when disabled",
            )
            .to_string(),
            dsp.dsp_enabled,
            false,
        ),
        (
            "direct",
            l(locale, "直通", "Direct"),
            l(
                locale,
                "保留设置，暂时输出未经处理的信号",
                "Keep settings and temporarily bypass processing",
            )
            .into(),
            dsp.direct_mode,
            false,
        ),
        (
            "eq",
            l(locale, "均衡器", "Equalizer"),
            eq_hint,
            dsp.eq_enabled,
            locked,
        ),
        (
            "crossfeed",
            l(locale, "交叉馈送", "Crossfeed"),
            l(
                locale,
                "让耳机的声像更接近音箱",
                "Give headphones a speaker-like soundstage",
            )
            .into(),
            dsp.crossfeed_enabled,
            locked,
        ),
    ];
    let mut card = hub_card(pal).flex_1().w_full()
        .px(px(22.))
        .pt(px(20.))
        .pb(px(22.))
        .rounded(px(20.))
        .gap(px(18.))
        .child(title)
        .child(
            div().flex().flex_col().children(rows.into_iter().map(
                |(key, label, hint, checked, disabled)| {
                    let bus = actions.clone();
                    let id = id.to_string();
                    div()
                        .py(px(12.))
                        .when(key == "master", |d| d.pt(px(0.)))
                        .when(key != "master", |d| {
                            d.border_t_1().border_color(pal.card_border)
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .when(disabled, |d| d.opacity(0.5))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight(600.))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.fg_muted)
                                        .child(hint),
                                ),
                        )
                        .child(zone_audit(
                            format!("zone-dsp-{key}"),
                            BohrSwitch::new(format!("zone-dsp-{key}-sw"), checked)
                                .disabled(busy || disabled)
                                .on_toggle(move |v, _, _| bus.emit(&edit(&id, key, v))),
                        ))
                },
            )),
        );
    let zid = id.to_string();
    let bus = actions.clone();
    card = card.child(
        div()
            .pt(px(16.))
            .border_t_1()
            .border_color(pal.card_border)
            .flex()
            .items_center()
            .gap(px(14.))
            .when(locked || !dsp.eq_enabled, |d| d.opacity(0.5))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight(600.))
                            .child(l(locale, "前级增益", "Preamp")),
                    )
                    .child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(l(
                        locale,
                        "均衡器之前的整体增益",
                        "Overall gain before the equalizer",
                    ))),
            )
            .child(
                div().flex_1().min_w(px(80.)).child(zone_audit(
                    "zone-dsp-preamp",
                    zone_visuals::Range::new(
                        "zone-dsp-preamp-sl",
                        f64::from(dsp.eq_preamp_db),
                        -24.,
                        12.,
                    )
                    .step(0.5)
                    .bipolar()
                    .disabled(busy || locked || !dsp.eq_enabled)
                    .on_change(move |v, committed, _, _| {
                        if committed {
                            bus.emit(&ZonesAction::UpdateZoneDsp {
                                zone_id: zid.clone(),
                                dsp_enabled: None,
                                direct_mode: None,
                                eq_enabled: None,
                                eq_preamp_db: Some(v as f32),
                                loudnorm_enabled: None,
                                crossfeed_enabled: None,
                                limiter_enabled: None,
                            });
                        }
                    }),
                )),
            )
            .child(
                div()
                    .w(px(62.))
                    .text_size(px(12.))
                    .text_color(pal.fg_muted)
                    .text_right()
                    .child(format!("{:+.1} dB", dsp.eq_preamp_db)),
            ),
    );
    if !dsp.scenes.is_empty() {
        let options =
            std::iter::once((None, l(locale, "不使用场景", "No Scene").to_string(), true)).chain(
                dsp.scenes
                    .iter()
                    .map(|s| (Some(s.id.clone()), s.name.clone(), s.enabled)),
            );
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight(650.))
                        .text_color(pal.fg_muted)
                        .child(l(locale, "场景", "Scenes")),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .children(options.enumerate().map(|(i, (scene, name, enabled))| {
                            let selected = dsp.active_scene_id == scene;
                            let pinned = scene.is_some() && dsp.pinned_scene_id == scene;
                            let bus = actions.clone();
                            let zid = id.to_string();
                            zone_audit(
                                format!("zone-dsp-scene-{i}"),
                                div()
                                    .id(SharedString::from(format!("zone-dsp-scene-btn-{i}")))
                                    .px(px(12.))
                                    .py(px(7.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if selected { pal.fg } else { pal.card_border })
                                    .bg(if selected { pal.fg } else { pal.card_bg })
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if selected { pal.card_bg } else { pal.fg })
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .when(!enabled || busy, |d| d.opacity(0.45))
                                    .when(enabled && !busy, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(if selected{pal.fg.opacity(0.86)}else{pal.hover_bg}))
                                    })
                                    .on_click(move |_, _, _| {
                                        if enabled && !busy {
                                            bus.emit(&ZonesAction::ApplyZoneDspScene {
                                                zone_id: zid.clone(),
                                                scene_id: scene.clone(),
                                            });
                                        }
                                    })
                                    .when(pinned, |d| {
                                        d.child(twilight_ui::icons::prime_icon(
                                            "thumbtack",
                                            px(12.),
                                            if selected{pal.card_bg}else{pal.fg_muted},
                                        ))
                                    })
                                    .child(name),
                            )
                        })),
                ),
        );
    }
    card.child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(if grouped{l(locale,"调整成员的处理时，同步组会短暂暂停，完成后自动继续。","Changing member processing briefly pauses the group, then resumes it.")}else{l(locale,"只作用于此声区；其他声区和输出桥不会重复处理。","Applies only to this zone; other zones and output bridges do not process it again.")})).into_any_element()
}
