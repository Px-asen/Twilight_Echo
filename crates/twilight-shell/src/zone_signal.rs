use super::*;
use crate::control_transition::{Timing, Tween};
use std::time::Instant;

fn label(t: ZoneSignalToneKind, lcl: UiLocale) -> &'static str {
    match t {
        ZoneSignalToneKind::Exact => l(lcl, "原样", "Original"),
        ZoneSignalToneKind::Adapted => l(lcl, "已转换", "Adapted"),
        ZoneSignalToneKind::Enhanced => l(lcl, "已处理", "Processed"),
        ZoneSignalToneKind::Fault => l(lcl, "异常", "Fault"),
        ZoneSignalToneKind::Idle => l(lcl, "待机", "Idle"),
    }
}
fn icon(id: &str) -> &'static str {
    match id {
        "source" => "file",
        "dsp" => "sliders-h",
        "decode" => "wave-pulse",
        "src" => "arrows-h",
        "clock" => "clock",
        "volume" => "volume-up",
        "transport" => "lock",
        "buffer" => "hourglass",
        _ => "desktop",
    }
}
pub(super) fn render(
    path: &ZoneSignalPathModel,
    selected: Option<&str>,
    grouped: bool,
    actions: &ZonesActions,
    locale: UiLocale,
    w: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let focused = selected
        .and_then(|id| path.nodes.iter().find(|n| n.id == id))
        .or_else(|| {
            path.nodes
                .iter()
                .find(|n| n.tone == ZoneSignalToneKind::Fault)
        })
        .or_else(|| {
            path.nodes.iter().find(|n| {
                matches!(
                    n.tone,
                    ZoneSignalToneKind::Enhanced | ZoneSignalToneKind::Adapted
                )
            })
        })
        .or_else(|| path.nodes.last());
    let narrow = w.viewport_size().width.as_f32()
        - 2. * (w.viewport_size().width.as_f32() * 0.034).clamp(22., 48.)
        - 46.
        < 760.;
    let mut stages: Vec<(&str, &str, Vec<&ZoneSignalNodeModel>)> = Vec::new();
    for n in &path.nodes {
        if let Some(stage) = stages.last_mut().filter(|s| s.0 == n.stage_id) {
            stage.2.push(n);
        } else {
            stages.push((&n.stage_id, &n.stage_label, vec![n]));
        }
    }
    let count = path.nodes.len().max(1) as f32;
    let mut chain = div()
        .flex()
        .gap(px(if narrow { 18. } else { 20. }))
        .when(narrow, |d| d.flex_col());
    for (_, stage_name, nodes) in stages {
        let mut row = div()
            .flex()
            .gap(px(if narrow { 6. } else { 20. }))
            .when(narrow, |d| d.flex_col());
        let total = nodes.len();
        for (index, n) in nodes.into_iter().enumerate() {
            let focus = focused.is_some_and(|f| f.id == n.id);
            let (bg, fg, line) = pal.tone_color(n.tone.badge_tone());
            let state = w.use_keyed_state(
                format!("zone-signal-hover-{}-{}", path.zone_id, n.id),
                cx,
                |_, _| false,
            );
            let hovered = *state.read(cx);
            let clock = w.use_keyed_state(
                format!("zone-signal-ink-{}-{}", path.zone_id, n.id),
                cx,
                |_, _| Tween::new(0., Instant::now()),
            );
            let target = if focus || hovered { 1. } else { 0. };
            let enabled = crate::control_transition::policy(w, cx) > 120;
            let (amount, moving) = clock.update(cx, |t, _| {
                t.sample(
                    target,
                    Timing {
                        duration: if enabled { 0.16 } else { 0. },
                        curve: twilight_ui::parse_css_easing("cubic-bezier(.2,0,0,1)"),
                        ..Default::default()
                    },
                    Instant::now(),
                    |a, b, t| a + (b - a) * t,
                )
            });
            if moving {
                w.request_animation_frame();
            }
            let bus = actions.clone();
            let id = n.id.clone();
            let (lead, rest) = n.value.split_once(" · ").unwrap_or((&n.value, ""));
            let reading = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .when(narrow, |d| d.flex_1().items_end().text_right())
                .when(!narrow, |d| d.items_center().text_center())
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .font_weight(FontWeight(650.))
                        .child(lead.to_string()),
                )
                .when(!rest.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(15.5))
                            .text_color(pal.fg_muted)
                            .child(rest.to_string()),
                    )
                });
            let mut button = div()
                .id(SharedString::from(format!("zone-path-node-btn-{}", n.id)))
                .relative()
                .w_full()
                .rounded(px(14.))
                .bg(if focus {
                    pal.subtle_bg.opacity(amount)
                } else {
                    pal.hover_bg.opacity(amount)
                })
                .flex()
                .gap(px(if narrow { 12. } else { 6. }))
                .when(narrow, |d| d.items_center().px(px(8.)).py(px(6.)))
                .when(!narrow, |d| {
                    d.flex_col()
                        .items_center()
                        .px(px(4.))
                        .pt(px(8.))
                        .pb(px(10.))
                })
                .cursor_pointer()
                .on_hover(move |v, _, cx| {
                    state.update(cx, |s, cx| {
                        *s = *v;
                        cx.notify();
                    })
                })
                .on_click(move |_, _, _| bus.emit(&ZonesAction::SelectSignalPathNode(id.clone())));
            if index > 0 || (!narrow && path.nodes.first().is_some_and(|f| f.id != n.id)) {
                if narrow {
                    button = button.child(
                        div()
                            .absolute()
                            .bg(line.opacity(0.7))
                            .left(px(26.))
                            .top(px(-10.))
                            .w(px(2.))
                            .h(px(14.)),
                    );
                } else {
                    button = button.child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, w, _| {
                                let start = b.left() - b.size.width / 2. - px(20.) + px(25.);
                                let end = b.left() + b.size.width / 2. - px(25.);
                                if end > start {
                                    w.paint_quad(gpui::fill(
                                        Bounds::new(
                                            point(start, b.top() + px(26.)),
                                            size(end - start, px(2.)),
                                        ),
                                        line.opacity(0.7),
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
            }
            button = button
                .child(
                    div()
                        .size(px(38.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(focus, |d| {
                            d.shadow(vec![
                                gpui::BoxShadow {
                                    color: pal.card_bg,
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(0.),
                                    spread_radius: px(2.),
                                    inset: false,
                                },
                                gpui::BoxShadow {
                                    color: line,
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(0.),
                                    spread_radius: px(4.),
                                    inset: false,
                                },
                            ])
                        })
                        .child(twilight_ui::icons::prime_icon(icon(&n.id), px(18.), fg)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .when(narrow, |d| d.flex_1())
                        .child(n.label.clone()),
                )
                .child(reading);
            row = row.child(
                zone_audit(format!("zone-path-node-{}", n.id), button)
                    .flex_1()
                    .min_w_0(),
            );
        }
        chain = chain.child(
            div()
                .min_w_0()
                .when(!narrow, |d| {
                    d.flex_basis(gpui::relative(total as f32 / count))
                        .flex_grow(1.)
                })
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg_muted)
                        .child(stage_name.to_string())
                        .child(div().flex_1().h(px(1.)).bg(pal.card_border)),
                )
                .child(row),
        );
    }
    let mut card = hub_card(pal)
        .px(px(22.))
        .pt(px(20.))
        .pb(px(22.))
        .rounded(px(20.))
        .gap(px(18.))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight(650.))
                                .child(l(locale, "信号链", "Signal Path")),
                        )
                        .child(div().text_size(px(12.5)).text_color(pal.fg_muted).child(
                            if grouped {
                                if locale.is_en() {
                                    format!(
                                        "Viewing member “{}”; select a member to switch",
                                        path.owner_name
                                    )
                                } else {
                                    format!("正在查看成员「{}」，点选成员可切换", path.owner_name)
                                }
                            } else if locale.is_en() {
                                format!("{} · Every change from source to output", path.owner_name)
                            } else {
                                format!("{} · 从音源到发声设备的每一处变化", path.owner_name)
                            },
                        )),
                )
                .child(hub_badge(
                    path.verdict_label.clone(),
                    path.verdict_tone.badge_tone(),
                    pal,
                )),
        )
        .child(chain);
    if let Some(n) = focused {
        let (_, fg, _) = pal.tone_color(n.tone.badge_tone());
        card = card.child(
            div()
                .px(px(16.))
                .py(px(14.))
                .rounded(px(14.))
                .bg(pal.subtle_bg)
                .flex()
                .items_start()
                .gap(px(14.))
                .child(
                    div()
                        .size(px(34.))
                        .flex_shrink_0()
                        .rounded(px(10.))
                        .bg(pal.card_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(twilight_ui::icons::prime_icon(icon(&n.id), px(17.), fg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight(650.))
                                        .child(n.label.clone()),
                                )
                                .child(hub_badge(label(n.tone, locale), n.tone.badge_tone(), pal)),
                        )
                        .child(div().text_size(px(12.5)).child(n.value.clone()))
                        .children(n.detail.iter().map(|s| {
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(format!("• {s}"))
                        })),
                ),
        );
    }
    card.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(14.))
            .children(
                [
                    ZoneSignalToneKind::Exact,
                    ZoneSignalToneKind::Adapted,
                    ZoneSignalToneKind::Enhanced,
                    ZoneSignalToneKind::Fault,
                ]
                .into_iter()
                .map(|t| {
                    let (_, fg, _) = pal.tone_color(t.badge_tone());
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.))
                        .text_color(pal.fg_muted)
                        .child(div().size(px(6.)).rounded_full().bg(fg))
                        .child(label(t, locale))
                }),
            )
            .child(
                div()
                    .when(!narrow, |d| d.ml_auto())
                    .text_size(px(11.))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "驱动回报的格式；DAC 内部处理未知",
                        "Driver-reported format; internal DAC processing is unknown",
                    )),
            ),
    )
    .into_any_element()
}
