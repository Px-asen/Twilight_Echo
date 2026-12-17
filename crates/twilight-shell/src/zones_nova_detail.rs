//! The selected room, opened full width below the wall: its figures, the signal path printed as
//! a rail of tone discs, the queue in song-list print, and the processing that belongs to it.
//! A sync group adds its alignment meter and the shared AutoMix transition.
use super::*;

/// Below this content width the queue and processing stack instead of sitting side by side.
const SPLIT: f32 = 980.;

// ---------------------------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------------------------

pub(super) fn zone(nz: &Nz, z: &ZoneDeviceCard, beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let mo = &nz.mo;
    let detail = m.zone_details.get(&z.id);
    let queue_total = detail.map_or(0, |d| d.queue_total);
    let other_ungrouped = m.zones.iter().any(|o| o.id != z.id && o.group_id.is_none());
    let handoff_disabled = z.group_id.is_some() || queue_total == 0 || !other_ungrouped;
    let is_bridge = z.id != "local";

    let kind_line = z
        .peer_name
        .as_deref()
        .map(|peer| format!("{} · {peer}", nz.t("输出桥", "Bridge")))
        .unwrap_or_else(|| z.kind.label_for(nz.locale).to_string());
    let status = if z.playing {
        nz.t("播放中", "Playing")
    } else if z.connected {
        nz.t("已暂停", "Paused")
    } else {
        nz.t("离线 / 未连接", "Offline / Disconnected")
    };
    let mut actions = vec![button(
        p,
        mo,
        "zone-handoff-btn",
        nz.t("接力到…", "Hand Off…"),
        Tone::Soft,
        Some(Lead::Hand),
        !handoff_disabled,
        nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Handoff(z.id.clone()))),
        w,
        cx,
    )];
    if is_bridge {
        actions.push(button(
            p,
            mo,
            "zone-connect-open-btn",
            if z.peer_name.is_some() { nz.t("重新连接", "Reconnect") } else { nz.t("连接输出桥", "Connect Bridge") },
            Tone::Ghost,
            Some(Lead::Plug),
            true,
            nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(z.id.clone()))),
            w,
            cx,
        ));
        actions.push(button(
            p,
            mo,
            "zone-remove-open-btn",
            nz.t("移除声区", "Remove Zone"),
            Tone::Danger,
            Some(Lead::Cross),
            true,
            nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Remove(z.id.clone()))),
            w,
            cx,
        ));
    }
    let head = heading(p, 0, &z.name, Some(format!("{kind_line} · {status}")), beat, actions);

    // Figures.
    let mut figs = vec![
        Fig::num(nz.t("音量", "Volume"), f64::from(z.volume) * 100., 0, "%"),
        Fig::num(nz.t("队列", "Queue"), queue_total as f64, 0, nz.t("首", "tracks")),
    ];
    if let Some(t) = z.telemetry.as_ref() {
        figs.push(Fig::num(nz.t("采样率", "Sample Rate"), f64::from(t.sample_rate_hz) / 1000., 1, "kHz"));
        figs.push(Fig::num(nz.t("声道", "Channels"), f64::from(t.channels), 0, "ch"));
        figs.push(Fig::num(nz.t("缓冲", "Buffer"), t.buffer_fill_ms, 0, "ms"));
        if let Some(rtt) = t.rtt_ms {
            figs.push(Fig::num(nz.t("往返延迟", "Round Trip"), rtt, 1, "ms"));
        }
    } else {
        figs.push(Fig::text(
            nz.t("状态", "State"),
            if z.playing {
                nz.t("播放中", "Playing")
            } else if z.connected || !is_bridge {
                nz.t("待播", "Ready")
            } else {
                nz.t("离线", "Offline")
            },
        ));
    }
    let figures = figures(p, figs, beat);

    // Signal path: the zone's own, or a quiet two-stage stand-in until it reports one.
    let fallback = ZoneSignalPathModel {
        zone_id: z.id.clone(),
        owner_name: z.name.clone(),
        verdict_label: if z.connected {
            nz.t("等待播放", "Waiting for Playback").to_string()
        } else {
            nz.t("未配对输出桥", "No Bridge Paired").to_string()
        },
        verdict_tone: if z.connected { ZoneSignalToneKind::Idle } else { ZoneSignalToneKind::Fault },
        nodes: vec![
            ZoneSignalNodeModel {
                id: "source".into(),
                stage_id: "core".into(),
                stage_label: "Core".into(),
                label: nz.t("音源解码", "Source Decode").into(),
                value: z.track_title.clone().unwrap_or_else(|| nz.t("空闲待播", "Idle").into()),
                tone: if z.track_title.is_some() { ZoneSignalToneKind::Exact } else { ZoneSignalToneKind::Idle },
                detail: vec![nz.t("实时信号链追踪就绪", "Live signal path tracking ready").into()],
            },
            ZoneSignalNodeModel {
                id: "output".into(),
                stage_id: "output".into(),
                stage_label: nz.t("输出设备", "Output Device").into(),
                label: z.kind.label_for(nz.locale).into(),
                value: z
                    .telemetry
                    .as_ref()
                    .map(|t| format!("{} · {} kHz / {} ch", t.wire_format, t.sample_rate_hz / 1000, t.channels))
                    .unwrap_or_else(|| "48.0 kHz / 2 ch".into()),
                tone: if z.connected { ZoneSignalToneKind::Exact } else { ZoneSignalToneKind::Fault },
                detail: vec![nz
                    .t("输出终端状态由驱动与输出桥实时回报", "Output status reported live by audio driver and bridge")
                    .into()],
            },
        ],
    };
    let path = detail.and_then(|d| d.signal_path.as_ref()).unwrap_or(&fallback);
    let signal = signal(nz, path, false, z.playing, beat, w, cx);

    let dsp = detail.map(|d| d.dsp.clone()).unwrap_or_default();
    let items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue = queue(
        nz,
        &z.id,
        false,
        items,
        queue_total,
        detail.and_then(|d| d.queue_index),
        z.playing,
        z.group_id.is_none(),
        beat,
        w,
        cx,
    );
    let processing = processing(nz, &z.id, &z.name, &dsp, z.group_id.is_some(), beat, w, cx);

    div()
        .flex()
        .flex_col()
        .gap(px(twilight_ui::nova::space(26.)))
        .w_full()
        .child(head)
        .child(figures)
        .child(rise(signal_wrap(signal), beat.out(0.2, 0.9), 22.))
        .child(pair(nz, queue, processing, beat))
        .into_any_element()
}

pub(super) fn group(nz: &Nz, g: &SyncGroupCard, beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let mo = &nz.mo;
    let detail = m.group_details.get(&g.id);
    let queue_total = detail.map_or(0, |d| d.queue_total);
    let automix_mode = detail.map_or("off", |d| d.automix_mode.as_str());
    let inspected_id = detail
        .and_then(|d| d.inspected_member_id.as_deref())
        .or_else(|| g.members.first().map(|m| m.zone_id.as_str()))
        .unwrap_or("local");
    let inspected_zone = m.zones.iter().find(|z| z.id == inspected_id);
    let inspected_detail = m.zone_details.get(inspected_id);
    let inspected_dsp = inspected_detail.map(|d| d.dsp.clone()).unwrap_or_default();

    let aside = if nz.en() {
        format!("Sync Group · {} zones · {}", g.members.len(), g.phase.label_for(nz.locale))
    } else {
        format!("同步组 · {} 个声区 · {}", g.members.len(), g.phase.label_for(nz.locale))
    };
    let dissolve = button(
        p,
        mo,
        "zone-dissolve-open-btn",
        nz.t("解除编组…", "Dissolve Group…"),
        Tone::Danger,
        Some(Lead::Unlink),
        true,
        nz.act(ZonesAction::OpenZoneDialog(ZoneDialogOpen::DissolveGroup(g.id.clone()))),
        w,
        cx,
    );
    let head = heading(p, 1, &g.name, Some(aside), beat, vec![dissolve]);

    let over = g.skew_ms.is_some_and(|s| s > g.tolerance_ms);
    let figs = vec![
        match g.skew_ms {
            Some(s) => Fig::num(nz.t("偏差", "Skew"), s, 2, "ms").tone(if over { p.warn } else { p.good }),
            None => Fig::text(nz.t("偏差", "Skew"), "—"),
        },
        match g.range_ms {
            Some(r) => Fig::num(nz.t("观测范围", "Range"), r, 2, "ms").prefix("±"),
            None => Fig::text(nz.t("观测范围", "Range"), "—"),
        },
        Fig::num(nz.t("容差", "Tolerance"), g.tolerance_ms, 1, "ms"),
        Fig::num(nz.t("成员", "Members"), g.members.len() as f64, 0, nz.t("个", "zones")),
        Fig::num(nz.t("音量", "Volume"), f64::from(g.volume) * 100., 0, "%"),
    ];
    let figures = figures(p, figs, beat);

    let align = alignment(nz, g, inspected_id, beat, w, cx);
    let mix = automix(nz, g, automix_mode, beat, w, cx);
    let wide = nz.cw >= 1080.;
    let meters = div()
        .flex()
        .gap(px(18.))
        .w_full()
        .when(!wide, |d| d.flex_col())
        .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.45).child(align))
        .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.).child(mix));

    let path = detail
        .and_then(|d| d.signal_path.as_ref())
        .or_else(|| inspected_detail.and_then(|d| d.signal_path.as_ref()));
    let signal_el = path.map(|sp| signal(nz, sp, true, g.playing, beat, w, cx));

    let items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue = queue(nz, &g.id, true, items, queue_total, detail.and_then(|d| d.queue_index), g.playing, true, beat, w, cx);
    let processing = processing(
        nz,
        inspected_id,
        inspected_zone.map_or(nz.t("成员声区", "Member Zone"), |z| z.name.as_str()),
        &inspected_dsp,
        true,
        beat,
        w,
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap(px(twilight_ui::nova::space(26.)))
        .w_full()
        .child(head)
        .child(figures)
        .child(rise(meters, beat.out(0.18, 0.9), 22.))
        .when_some(signal_el, |d, s| d.child(rise(signal_wrap(s), beat.out(0.26, 0.9), 22.)))
        .child(pair(nz, queue, processing, beat))
        .into_any_element()
}

fn signal_wrap(el: AnyElement) -> Div {
    div().w_full().child(el)
}

/// Queue and processing: side by side on wide pages, stacked on narrow ones.
fn pair(nz: &Nz, left: AnyElement, right: AnyElement, beat: &Beat) -> AnyElement {
    let narrow = nz.cw < SPLIT;
    rise(
        div()
            .flex()
            .items_stretch()
            .gap(px(18.))
            .w_full()
            .when(narrow, |d| d.flex_col())
            .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.12).child(left))
            .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.88).child(right)),
        beat.out(0.3, 0.9),
        22.,
    )
}

// ---------------------------------------------------------------------------------------------
// Figures
// ---------------------------------------------------------------------------------------------

enum FigV {
    Num(f64, usize),
    Text(String),
}

struct Fig {
    label: &'static str,
    value: FigV,
    unit: &'static str,
    prefix: &'static str,
    tone: Option<Hsla>,
}

impl Fig {
    fn num(label: &'static str, v: f64, digits: usize, unit: &'static str) -> Self {
        Self { label, value: FigV::Num(v, digits), unit, prefix: "", tone: None }
    }
    fn text(label: &'static str, v: impl Into<String>) -> Self {
        Self { label, value: FigV::Text(v.into()), unit: "", prefix: "", tone: None }
    }
    fn tone(mut self, c: Hsla) -> Self {
        self.tone = Some(c);
        self
    }
    fn prefix(mut self, s: &'static str) -> Self {
        self.prefix = s;
        self
    }
}

/// A row of large printed numbers that count up when the detail opens.
fn figures(p: &Pal, figs: Vec<Fig>, beat: &Beat) -> AnyElement {
    let mut row = div().flex().flex_wrap().w_full().gap_y(px(18.));
    for (i, f) in figs.into_iter().enumerate() {
        let k = beat.out(0.08 + 0.05 * i as f32, 1.1);
        let text = match f.value {
            FigV::Num(v, d) => format!("{}{:.*}", f.prefix, d, v * f64::from(k)),
            FigV::Text(s) => s,
        };
        let cell = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_1()
            .min_w(px(116.))
            .px(px(22.))
            .when(i == 0, |d| d.pl(px(2.)))
            .when(i > 0, |d| d.border_l_1().border_color(p.hair))
            .child(hei(12.5, FontWeight::MEDIUM).text_color(p.mute).whitespace_nowrap().child(f.label))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(5.))
                    .child(figure(twilight_ui::nova::title(30.), FontWeight::SEMIBOLD).text_color(f.tone.unwrap_or(p.ink)).child(text))
                    .when(!f.unit.is_empty(), |d| {
                        d.child(hei(13., FontWeight::MEDIUM).text_color(p.mute).whitespace_nowrap().child(f.unit))
                    }),
            );
        row = row.child(rise(cell, k, 12.));
    }
    row.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Signal path
// ---------------------------------------------------------------------------------------------

fn tone_word(t: ZoneSignalToneKind, nz: &Nz) -> &'static str {
    match t {
        ZoneSignalToneKind::Exact => nz.t("原样", "Original"),
        ZoneSignalToneKind::Adapted => nz.t("已转换", "Adapted"),
        ZoneSignalToneKind::Enhanced => nz.t("已处理", "Processed"),
        ZoneSignalToneKind::Fault => nz.t("异常", "Fault"),
        ZoneSignalToneKind::Idle => nz.t("待机", "Idle"),
    }
}

fn node_icon(id: &str) -> &'static str {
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

/// Printed dots from the previous disc to this one, with pulses riding them while music plays.
/// `gap` is the space between cells; cells share one width, so the previous centre is known.
fn connector(tone: Hsla, cy: f32, radius: f32, gap: f32, reveal: f32, amp: f32, phase: f32, seed: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let cw = b.size.width.as_f32();
            let x0 = -gap - cw / 2. + radius + 7.;
            let x1 = cw / 2. - radius - 7.;
            if x1 <= x0 || reveal <= 0.01 {
                return;
            }
            let end = x0 + (x1 - x0) * reveal;
            let mut polys: Vec<Pts> = Vec::new();
            let mut x = x0;
            while x <= end {
                polys.push(circle_pts(x, cy, 1.15, 8));
                x += 5.5;
            }
            fill_polys(w, o, &polys, tone.opacity(0.5));
            if amp > 0.01 && reveal >= 0.99 {
                for n in 0..2 {
                    let t = (phase * 0.7 + seed * 0.37 + n as f32 * 0.5).rem_euclid(1.);
                    let px_ = x0 + (x1 - x0) * t;
                    dot(w, o, (px_, cy), 2.4, tone.opacity(amp * (t * PI).sin()));
                }
            }
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn signal(
    nz: &Nz,
    path: &ZoneSignalPathModel,
    grouped: bool,
    playing: bool,
    beat: &Beat,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let selected = nz.m.selected_signal_node_id.as_deref();
    let focused = selected
        .and_then(|id| path.nodes.iter().find(|n| n.id == id))
        .or_else(|| path.nodes.iter().find(|n| n.tone == ZoneSignalToneKind::Fault))
        .or_else(|| {
            path.nodes
                .iter()
                .find(|n| matches!(n.tone, ZoneSignalToneKind::Enhanced | ZoneSignalToneKind::Adapted))
        })
        .or_else(|| path.nodes.last());
    let narrow = nz.cw - 48. < 760.;
    let amp = glide(format!("zs-amp-{}", path.zone_id), if playing { 1. } else { 0. }, 0.9, mo, w, cx);
    let phase = drive(format!("zs-phase-{}", path.zone_id), 0.9 * amp, mo, w, cx);

    let mut stages: Vec<(&str, &str, Vec<&ZoneSignalNodeModel>)> = Vec::new();
    for n in &path.nodes {
        if let Some(stage) = stages.last_mut().filter(|s| s.0 == n.stage_id) {
            stage.2.push(n);
        } else {
            stages.push((&n.stage_id, &n.stage_label, vec![n]));
        }
    }
    let count = path.nodes.len().max(1) as f32;
    let gap = 16.;
    let disc = if narrow { 38. } else { 48. };
    let mut chain = div().flex().w_full().gap(px(if narrow { 14. } else { gap })).when(narrow, |d| d.flex_col());
    let mut global = 0usize;
    for (_, stage_name, nodes) in stages {
        let mut row = div().flex().w_full().gap(px(if narrow { 2. } else { gap })).when(narrow, |d| d.flex_col());
        for (index, n) in nodes.iter().enumerate() {
            let gi = global;
            global += 1;
            let tone = tone_of(n.tone, p);
            let is_focus = focused.is_some_and(|f| f.id == n.id);
            let fk = glide(format!("zs-focus-{}-{}", path.zone_id, n.id), if is_focus { 1. } else { 0. }, 0.36, mo, w, cx);
            let pid = format!("zone-path-node-{}", n.id);
            let (over, hv) = hover(format!("{pid}-zn-hover"), mo, w, cx);
            let pop = back(beat.lin(0.22 + 0.06 * gi as f32, 0.6)).max(0.01);
            let reveal = beat.out(0.18 + 0.06 * gi as f32, 0.7);
            let page = p.lift;
            let disc_el = div()
                .size(px(disc))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(mix(tone.opacity(if p.dark { 0.2 } else { 0.14 }), tone, 0.85 * fk))
                .when(fk > 0.01, |d| {
                    d.shadow(vec![
                        BoxShadow {
                            color: page,
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(3.),
                            inset: false,
                        },
                        BoxShadow {
                            color: tone.opacity(0.55 * fk),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(3. + 3.5 * fk),
                            inset: false,
                        },
                    ])
                })
                .child(twilight_ui::icons::prime_icon(
                    node_icon(&n.id),
                    px(if narrow { 16. } else { 19. }),
                    mix(tone, on_color(tone), fk),
                ));
            let disc_el = posed(disc_el, pop * (1. + 0.05 * hv), 0., 0.);
            let (lead, rest) = n.value.split_once(" · ").unwrap_or((&n.value, ""));
            let mut body = div()
                .relative()
                .w_full()
                .flex()
                .rounded(twilight_ui::nova::rad(18.))
                .bg(mix(p.field.opacity(0.), p.field, hv.max(0.6 * fk)))
                .child(fill());
            if narrow {
                if index > 0 {
                    body = body.child(
                        div()
                            .absolute()
                            .left(px(8. + disc / 2. - 1.))
                            .top(px(-6.))
                            .w(px(2.))
                            .h(px(12.))
                            .rounded_full()
                            .bg(tone.opacity(0.5 * reveal)),
                    );
                }
                body = body
                    .items_center()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(7.))
                    .child(disc_el)
                    .child(hei(12.5, FontWeight::MEDIUM).flex_1().min_w_0().text_color(p.mute).child(n.label.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .min_w_0()
                            .child(hei(13., FontWeight::SEMIBOLD).text_right().text_color(p.ink).child(lead.to_string()))
                            .when(!rest.is_empty(), |d| {
                                d.child(hei(11.5, FontWeight::NORMAL).text_right().text_color(p.mute).child(rest.to_string()))
                            }),
                    );
            } else {
                if gi > 0 {
                    body = body.child(
                        connector(tone, 10. + disc / 2., disc / 2., gap, reveal, amp, phase, gi as f32)
                            .absolute()
                            .inset_0(),
                    );
                }
                body = body
                    .flex_col()
                    .items_center()
                    .gap(px(9.))
                    .px(px(6.))
                    .pt(px(10.))
                    .pb(px(14.))
                    .child(disc_el)
                    .child(hei(12., FontWeight::MEDIUM).text_center().text_color(p.mute).child(n.label.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .min_w_0()
                            .child(hei(13.5, FontWeight::SEMIBOLD).text_center().text_color(p.ink).child(lead.to_string()))
                            .when(!rest.is_empty(), |d| {
                                d.child(hei(11.5, FontWeight::NORMAL).text_center().text_color(p.mute).child(rest.to_string()))
                            }),
                    );
            }
            let accent = p.accent;
            let cell = press(pid, n.label.clone(), true, body, nz.act(ZonesAction::SelectSignalPathNode(n.id.clone())))
                .flex_1()
                .min_w_0()
                .aria_selected(is_focus)
                .focus_visible(move |s| s.shadow(ring(accent)))
                .on_hover(track_hover(&over));
            row = row.child(cell);
        }
        let total = nodes.len();
        chain = chain.child(
            div()
                .min_w_0()
                .when(!narrow, |d| d.flex_basis(gpui::relative(total as f32 / count)).flex_grow(1.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(hei(12., FontWeight::SEMIBOLD).text_color(p.mute).whitespace_nowrap().child(stage_name.to_string()))
                        .child(div().flex_1().h(px(1.)).bg(p.hair)),
                )
                .child(row),
        );
    }

    let sub = if grouped {
        if nz.en() {
            format!("Viewing member “{}”; select a member to switch", path.owner_name)
        } else {
            format!("正在查看成员「{}」，点选成员可切换", path.owner_name)
        }
    } else if nz.en() {
        format!("{} · Every change from source to output", path.owner_name)
    } else {
        format!("{} · 从音源到发声设备的每一处变化", path.owner_name)
    };
    let verdict = tone_of(path.verdict_tone, p);
    let mut card = panel(p)
        .child(panel_head(
            p,
            2,
            nz.t("信号链", "Signal Path"),
            sub,
            Some(badge(path.verdict_label.clone(), verdict, p).into_any_element()),
        ))
        .child(chain);

    if let Some(n) = focused {
        let tone = tone_of(n.tone, p);
        let t = run(format!("zs-pick-{}", path.zone_id), signature(&n.id), w, cx);
        let k = nz.ease(t, 0.55);
        let info = div()
            .flex()
            .items_start()
            .gap(px(16.))
            .px(px(18.))
            .py(px(16.))
            .rounded(twilight_ui::nova::rad(20.))
            .bg(tone.opacity(if p.dark { 0.1 } else { 0.07 }))
            .child(
                div()
                    .size(px(40.))
                    .flex_shrink_0()
                    .rounded(twilight_ui::nova::rad(13.))
                    .bg(p.lift)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(twilight_ui::icons::prime_icon(node_icon(&n.id), px(18.), tone)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(10.))
                            .child(hei(14.5, FontWeight::BOLD).text_color(p.ink).child(n.label.clone()))
                            .child(badge(tone_word(n.tone, nz), tone, p)),
                    )
                    .child(hei(13., FontWeight::MEDIUM).text_color(p.soft).child(n.value.clone()))
                    .children(n.detail.iter().map(|s| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(div().mt(px(8.)).size(px(4.)).flex_shrink_0().rounded_full().bg(tone.opacity(0.7)))
                            .child(note(s.clone(), p.mute).flex_1().min_w_0())
                    })),
            );
        card = card.child(rise(info, k, 10.));
    }

    let legend = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(16.))
        .children(
            [ZoneSignalToneKind::Exact, ZoneSignalToneKind::Adapted, ZoneSignalToneKind::Enhanced, ZoneSignalToneKind::Fault]
                .into_iter()
                .map(|t| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(7.)).rounded_full().bg(tone_of(t, p)))
                        .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(tone_word(t, nz)))
                }),
        )
        .child(
            hei(12., FontWeight::NORMAL)
                .when(!narrow, |d| d.ml_auto())
                .text_color(p.mute)
                .child(nz.t("驱动回报的格式；DAC 内部处理未知", "Driver-reported format; internal DAC processing is unknown")),
        );
    card.child(legend).into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Queue
// ---------------------------------------------------------------------------------------------

/// Three bars that dance while the current track plays.
fn bars(color: Hsla, phase: f32, amp: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            for i in 0..3 {
                let f = 0.5 + 0.5 * (phase * TAU * 1.3 + i as f32 * 2.1).sin();
                let h = 4. + 10. * (f * amp + 0.25 * (1. - amp));
                let x = 1. + i as f32 * 5.;
                fill_polys(w, o, &[vec![(x, 15. - h), (x + 3., 15. - h), (x + 3., 15.), (x, 15.)]], color);
            }
        },
    )
    .w(px(16.))
    .h(px(16.))
    .flex_shrink_0()
    .into_any_element()
}

fn search_mark(color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            stroke_line(w, o, &circle_pts(6.5, 6.5, 4.6, 32), true, 1.7, color);
            stroke_line(w, o, &[(10., 10.), (13.6, 13.6)], false, 1.8, color);
        },
    )
    .w(px(15.))
    .h(px(15.))
    .flex_shrink_0()
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn queue(
    nz: &Nz,
    target: &str,
    is_group: bool,
    items: &[ZoneQueueItemModel],
    total: usize,
    current: Option<usize>,
    playing: bool,
    can_load: bool,
    beat: &Beat,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let mo = &nz.mo;
    let busy = m.queue_loading;
    let open = m.queue_loader_target.as_deref() == Some(target);
    let index = current.unwrap_or(0);
    let rows: Vec<_> = items.iter().enumerate().take(6).collect();
    let remaining = total.saturating_sub(index + rows.len());
    let caption = if total == 0 {
        nz.t("尚未载入音乐", "No music loaded").to_string()
    } else if nz.en() {
        format!("Track {} / {total}", (index + 1).min(total))
    } else {
        format!("第 {} / {total} 首", (index + 1).min(total))
    };
    let open_btn = (can_load && !open).then(|| {
        let (bus, t) = (nz.a.clone(), target.to_owned());
        button(
            p,
            mo,
            "zone-queue-open-btn",
            nz.t("从曲库载入", "Load from Library"),
            Tone::Soft,
            Some(Lead::Plus),
            true,
            Rc::new(move |w: &mut Window, _: &mut App| {
                bus.emit(&ZonesAction::OpenQueueLoader(t.clone()));
                w.refresh();
            }),
            w,
            cx,
        )
    });
    let mut card = panel(p).flex_1().child(panel_head(p, 3, nz.t("队列", "Queue"), caption, open_btn));

    let amp = glide(format!("zq-amp-{target}"), if playing { 1. } else { 0. }, 0.6, mo, w, cx);
    let phase = drive(format!("zq-phase-{target}"), amp, mo, w, cx);
    if rows.is_empty() {
        let spin = drive(format!("zq-idle-{target}"), 0.08, mo, w, cx);
        card = card.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .py(px(30.))
                .child(
                    div()
                        .relative()
                        .size(px(64.))
                        .mb(px(4.))
                        .child(hollow(p.mute.opacity(0.7), 64., spin, 1.5))
                        .child(div().absolute().inset_0().flex().items_center().justify_center().child(mark(4, p.mute, 18.))),
                )
                .child(hei(15., FontWeight::SEMIBOLD).text_color(p.ink).child(if is_group {
                    nz.t("组队列为空", "The group queue is empty")
                } else {
                    nz.t("这个声区还没有队列", "This zone has no queue yet")
                }))
                .child(note(
                    nz.t("每个声区的队列彼此独立，载入后保持暂停待播。", "Each zone has its own queue; loading leaves it paused."),
                    p.mute,
                )),
        );
    } else {
        let mut list = div().flex().flex_col().gap(px(2.)).w_full();
        for (position, item) in &rows {
            let is_current = *position == 0;
            let k = beat.out(0.3 + 0.045 * *position as f32, 0.7);
            let lead: AnyElement = if is_current && playing {
                bars(p.accent, phase, amp)
            } else {
                figure(12.5, FontWeight::MEDIUM)
                    .text_color(if is_current { p.accent } else { p.mute })
                    .child(format!("{}", index + position + 1))
                    .into_any_element()
            };
            let row = div()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .py(px(9.))
                .rounded(twilight_ui::nova::rad(18.))
                .when(is_current, |d| d.bg(p.wash))
                .child(div().w(px(22.)).flex().justify_center().flex_shrink_0().child(lead))
                .child(
                    div()
                        .size(px(44.))
                        .flex_shrink_0()
                        .rounded(twilight_ui::nova::rad(12.))
                        .child(CoverImg::new(item.cover_url.clone(), px(44.), px(12.)).fallback_slot(ThemeIconSlot::PlaybackQueue)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            hei(14., FontWeight::SEMIBOLD)
                                .text_color(if is_current { p.accent } else { p.ink })
                                .truncate()
                                .child(item.title.clone()),
                        )
                        .child(hei(12.5, FontWeight::NORMAL).text_color(p.mute).truncate().child(if item.artist.is_empty() {
                            nz.t("未知艺术家", "Unknown Artist").to_string()
                        } else {
                            item.artist.clone()
                        })),
                )
                .child(if is_current {
                    hei(12., FontWeight::SEMIBOLD)
                        .flex_shrink_0()
                        .text_color(p.accent)
                        .child(if playing { nz.t("正在播放", "Playing") } else { nz.t("当前", "Current") })
                        .into_any_element()
                } else {
                    figure(12.5, FontWeight::MEDIUM)
                        .flex_shrink_0()
                        .text_color(p.mute)
                        .child(format_duration_mmss(item.duration))
                        .into_any_element()
                });
            list = list.child(rise(row, k, 10.));
        }
        card = card.child(list);
    }
    if remaining > 0 {
        card = card.child(hei(12.5, FontWeight::MEDIUM).pl(px(12.)).text_color(p.mute).child(if nz.en() {
            format!("{remaining} more tracks")
        } else {
            format!("之后还有 {remaining} 首")
        }));
    }

    if can_load && open {
        let focus = make_focus_handle("zone-queue-search", w, cx);
        let mounted = w.use_keyed_state("zone-queue-open-focus", cx, |_, _| None::<String>);
        if mounted.read(cx).as_deref() != Some(target) {
            focus.focus(w, cx);
            mounted.update(cx, |v, _| *v = Some(target.into()));
        }
        let focused = focus.is_focused(w);
        let reveal = zone_pick_request(w, cx);
        let scroll = w.use_keyed_state("zones-page-scroll-handle", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let load = if is_group {
            ZonesAction::LoadGroupQueue { group_id: target.into(), query: m.queue_search_input.clone() }
        } else {
            ZonesAction::LoadZoneQueue { zone_id: target.into(), query: m.queue_search_input.clone() }
        };
        let (b_change, b_submit, keyboard_load) = (nz.a.clone(), nz.a.clone(), load.clone());
        let input = BohrInput::new("zone-queue-search-input", m.queue_search_input.clone())
            .placeholder(nz.t("曲名、艺术家或专辑；留空使用整个曲库", "Title, artist or album; leave blank for all music"))
            .track_focus(focus)
            .disabled(busy)
            .font_size(13.5)
            .on_change(move |value, w, _| {
                b_change.emit(&ZonesAction::UpdateQueueSearch(value));
                w.refresh();
            })
            .on_submit(move |_, _, _| {
                if !busy {
                    b_submit.emit(&keyboard_load);
                }
            })
            .h(px(44.))
            .flex_1()
            .min_w_0()
            .border_0()
            .bg(gpui::transparent_black())
            .px(px(2.))
            .rounded_none();
        let field = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(46.))
            .pl(px(16.))
            .pr(px(8.))
            .rounded_full()
            .bg(p.field)
            .border_1()
            .border_color(if focused { p.accent.opacity(0.7) } else { p.hair })
            .child(search_mark(if focused { p.accent } else { p.mute }))
            .child(zone_audit("zone-queue-search-in", input).flex_1().min_w_0());
        let t = target.to_owned();
        let holder = div()
            .flex_1()
            .min_w(px(200.))
            .on_children_prepainted(move |bounds, w, _| {
                if reveal.borrow().as_deref() == Some(t.as_str())
                    && let Some(b) = bounds.first()
                {
                    reveal.borrow_mut().take();
                    let off = scroll.offset();
                    scroll.set_offset(point(off.x, off.y + scroll.bounds().origin.y + px(70.) - b.origin.y));
                    w.refresh();
                }
            })
            .child(field);
        let since = run(format!("zq-open-{target}"), signature(open), w, cx);
        let loader = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .rounded(twilight_ui::nova::rad(22.))
            .bg(p.paper)
            .child(hei(14., FontWeight::BOLD).text_color(p.ink).child(nz.t("从曲库载入新队列", "Load a new queue from Library")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(holder)
                    .child(button(
                        p,
                        mo,
                        "zone-queue-load-btn",
                        nz.t("载入并暂停", "Load and Pause"),
                        Tone::Solid,
                        None,
                        !busy,
                        nz.act(load),
                        w,
                        cx,
                    ))
                    .child(button(
                        p,
                        mo,
                        "zone-queue-cancel-btn",
                        nz.t("取消", "Cancel"),
                        Tone::Ghost,
                        None,
                        !busy,
                        nz.act(ZonesAction::CloseQueueLoader),
                        w,
                        cx,
                    )),
            )
            .child(note(
                if is_group {
                    nz.t(
                        "替换整个同步组的队列，载入后保持暂停，不影响其他声区。",
                        "Replace the group queue and leave it paused; other zones are unaffected.",
                    )
                } else {
                    nz.t(
                        "替换此声区的队列，载入后保持暂停，不影响其他声区。",
                        "Replace this zone's queue and leave it paused; other zones are unaffected.",
                    )
                },
                p.mute,
            ));
        card = card.child(rise(loader, nz.ease(since, 0.6), 12.));
    } else {
        let mounted = w.use_keyed_state("zone-queue-open-focus", cx, |_, _| None::<String>);
        mounted.update(cx, |v, _| *v = None);
        if !can_load {
            card = card.child(note(
                nz.t("此声区正在同步组中，请在同步组里更换队列。", "This zone belongs to a sync group. Change its queue from the group."),
                p.mute,
            ));
        }
    }
    card.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Processing
// ---------------------------------------------------------------------------------------------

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

#[allow(clippy::too_many_arguments)]
fn processing(
    nz: &Nz,
    id: &str,
    owner: &str,
    dsp: &ZoneDspModel,
    grouped: bool,
    _beat: &Beat,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let busy = nz.m.busy;
    let locked = !dsp.dsp_enabled || dsp.direct_mode;
    let (status, tone) = if dsp.direct_mode {
        (nz.t("直通", "Direct"), info(p))
    } else if !dsp.dsp_enabled {
        (nz.t("未处理", "Unprocessed"), p.mute)
    } else {
        (nz.t("处理中", "Processing"), p.warn)
    };
    let sub = if nz.en() {
        format!("DSP settings for “{owner}”; each zone is independent")
    } else {
        format!("「{owner}」的 DSP 设置，各声区互不影响")
    };
    let eq_hint = if nz.en() {
        format!(
            "{} EQ · {} bands",
            if dsp.eq_mode == "parametric" { "Parametric" } else { "Graphic" },
            dsp.eq_band_count
        )
    } else {
        format!("{}均衡 · {} 段", if dsp.eq_mode == "parametric" { "参量" } else { "图示" }, dsp.eq_band_count)
    };
    let rows = [
        (
            "master",
            nz.t("DSP 处理", "DSP Processing"),
            nz.t("关闭后不运行任何处理节点", "No processing nodes run when disabled").to_string(),
            dsp.dsp_enabled,
            false,
        ),
        (
            "direct",
            nz.t("直通", "Direct"),
            nz.t("保留设置，暂时输出未经处理的信号", "Keep settings and temporarily bypass processing").to_string(),
            dsp.direct_mode,
            false,
        ),
        ("eq", nz.t("均衡器", "Equalizer"), eq_hint, dsp.eq_enabled, locked),
        (
            "crossfeed",
            nz.t("交叉馈送", "Crossfeed"),
            nz.t("让耳机的声像更接近音箱", "Give headphones a speaker-like soundstage").to_string(),
            dsp.crossfeed_enabled,
            locked,
        ),
    ];
    let mut switches = div().flex().flex_col().gap(px(6.)).w_full();
    for (key, label, hint, checked, disabled) in rows {
        switches = switches.child(switch_row(
            format!("zone-dsp-{key}"),
            label,
            &hint,
            checked,
            !busy && !disabled,
            nz.act(edit(id, key, !checked)),
            p,
            mo,
            w,
            cx,
        ));
    }

    // Preamp: commit-only, held at the released value until the model catches up.
    let sc = scrub(format!("zn-preamp-{id}"), w, cx);
    let gain = scrubbed(&sc, f64::from(dsp.eq_preamp_db), 0.01);
    let preamp_off = busy || locked || !dsp.eq_enabled;
    let preamp = {
        let (sc, bus, zid) = (sc.clone(), nz.a.clone(), id.to_owned());
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(14.))
            .py(px(13.))
            .rounded(twilight_ui::nova::rad(18.))
            .bg(p.field)
            .when(locked || !dsp.eq_enabled, |d| d.opacity(0.55))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).child(nz.t("前级增益", "Preamp")))
                            .child(hei(12., FontWeight::NORMAL).text_color(p.mute).child(nz.t(
                                "均衡器之前的整体增益",
                                "Overall gain before the equalizer",
                            ))),
                    )
                    .child(figure(15., FontWeight::SEMIBOLD).text_color(p.ink).child(format!("{gain:+.1} dB"))),
            )
            .child(slider(
                format!("zn-preamp-sl-{id}"),
                "zone-dsp-preamp",
                gain,
                (-24., 12., 0.5),
                0.,
                preamp_off,
                p,
                mo,
                w,
                cx,
                move |v, committed, w, _| {
                    scrub_change(&sc, v, committed);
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
                    w.refresh();
                },
            ))
    };

    let mut card = panel(p)
        .flex_1()
        .child(panel_head(p, 1, nz.t("处理", "Processing"), sub, Some(badge(status, tone, p).into_any_element())))
        .child(switches)
        .child(preamp);

    if !dsp.scenes.is_empty() {
        let options = std::iter::once((None, nz.t("不使用场景", "No Scene").to_string(), true))
            .chain(dsp.scenes.iter().map(|s| (Some(s.id.clone()), s.name.clone(), s.enabled)));
        let mut chips = div().flex().flex_wrap().gap(px(8.));
        for (i, (scene, name, enabled)) in options.enumerate() {
            let selected = dsp.active_scene_id == scene;
            let pinned = scene.is_some() && dsp.pinned_scene_id == scene;
            let can = enabled && !busy;
            let cid = format!("zone-dsp-scene-{i}");
            let (over, hv) = hover(format!("{cid}-zn-hover"), mo, w, cx);
            let hv = if can { hv } else { 0. };
            let sk = glide(format!("{cid}-zn-sel-{id}"), if selected { 1. } else { 0. }, 0.32, mo, w, cx);
            let bg = mix(mix(p.field, p.hover_field(), hv), p.accent, sk);
            let fg = mix(p.ink, p.on, sk);
            let bus = nz.a.clone();
            let zid = id.to_owned();
            let act: Act = Rc::new(move |_: &mut Window, _: &mut App| {
                if can {
                    bus.emit(&ZonesAction::ApplyZoneDspScene { zone_id: zid.clone(), scene_id: scene.clone() });
                }
            });
            let accent = p.accent;
            let body = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(7.))
                .h(px(34.))
                .px(px(14.))
                .rounded_full()
                .bg(bg)
                .text_color(fg)
                .child(fill())
                .when(sk > 0.02, |d| d.child(tick_mark(fg, 12., sk, 1.8)))
                .when(pinned, |d| d.child(twilight_ui::icons::prime_icon("thumbtack", px(12.), mix(p.mute, p.on, sk))))
                .child(hei(13., FontWeight::SEMIBOLD).whitespace_nowrap().child(name.clone()));
            let el = press(cid, name, can, body, act)
                .aria_selected(selected)
                .focus_visible(move |s| s.shadow(ring(accent)))
                .on_hover(track_hover(&over))
                .when(!can, |d| d.opacity(0.45));
            chips = chips.child(posed(el, 1. + 0.04 * hv, 0., 0.));
        }
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(hei(13., FontWeight::BOLD).text_color(p.soft).child(nz.t("场景", "Scenes")))
                .child(chips),
        );
    }
    card.child(note(
        if grouped {
            nz.t(
                "调整成员的处理时，同步组会短暂暂停，完成后自动继续。",
                "Changing member processing briefly pauses the group, then resumes it.",
            )
        } else {
            nz.t(
                "只作用于此声区；其他声区和输出桥不会重复处理。",
                "Applies only to this zone; other zones and output bridges do not process it again.",
            )
        },
        p.mute,
    ))
    .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Sync group: alignment and AutoMix
// ---------------------------------------------------------------------------------------------

fn alignment(nz: &Nz, g: &SyncGroupCard, inspected: &str, beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let gid = g.id.clone();
    let align = compute_sync_alignment_metrics(g);
    let step: usize = match g.phase {
        SyncPhaseKind::Idle | SyncPhaseKind::Completed | SyncPhaseKind::Failed => 0,
        SyncPhaseKind::Preparing | SyncPhaseKind::Rebuffering => 1,
        SyncPhaseKind::Armed => 2,
        SyncPhaseKind::Playing => 3,
    };
    let steps = [
        nz.t("暂停待播", "Paused"),
        nz.t("缓冲准备", "Pre-buffering"),
        nz.t("定时对齐", "Timed Sync"),
        nz.t("同步播放", "Sync Playing"),
    ];
    let range_ms = g.range_ms.unwrap_or(0.);
    let badge_text = if align.measured {
        if nz.en() {
            format!("Skew {:.2} ms · Range ±{:.2} ms · Tol {:.1} ms", align.skew_ms, range_ms, g.tolerance_ms)
        } else {
            format!("偏差 {:.2} ms · 观测范围 ±{:.2} ms · 容差 {:.1} ms", align.skew_ms, range_ms, g.tolerance_ms)
        }
    } else if nz.en() {
        format!("Tolerance {:.1} ms · Waiting for playback", g.tolerance_ms)
    } else {
        format!("容差 {:.1} ms · 等待起播测量", g.tolerance_ms)
    };
    let good = align.aligned || !align.measured;
    let tone = if good { p.good } else { p.warn };

    // The four steps: a rail that fills to the current step, whose head sends out a ping.
    let reached = glide(format!("zga-step-{gid}"), step as f32, 0.7, mo, w, cx) * beat.out(0.2, 1.);
    let ping = drive(format!("zga-ping-{gid}"), 0.8, mo, w, cx);
    let (accent, track, mute, page) = (p.accent, p.track(), p.mute, p.lift);
    let rail = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let bw = b.size.width.as_f32();
            let cy = 14.;
            let xs: Vec<f32> = (0..4).map(|i| bw * (2. * i as f32 + 1.) / 8.).collect();
            let seg = |w: &mut Window, a: f32, z: f32, c: Hsla| {
                if z > a {
                    fill_polys(w, o, &[vec![(a, cy - 1.5), (z, cy - 1.5), (z, cy + 1.5), (a, cy + 1.5)]], c);
                }
            };
            seg(w, xs[0], xs[3], track);
            let head = xs[0] + (xs[3] - xs[0]) * (reached / 3.).clamp(0., 1.);
            seg(w, xs[0], head, accent);
            for (i, x) in xs.iter().enumerate() {
                let fi = i as f32;
                if fi <= reached + 0.02 {
                    dot(w, o, (*x, cy), 7., page);
                    dot(w, o, (*x, cy), 5.5, accent);
                } else {
                    dot(w, o, (*x, cy), 7., page);
                    stroke_line(w, o, &circle_pts(*x, cy, 5., 28), true, 1.6, mute);
                }
            }
            let f = ping.rem_euclid(1.);
            let xh = xs[0] + (xs[3] - xs[0]) * (reached.round() / 3.).clamp(0., 1.);
            stroke_line(w, o, &circle_pts(xh, cy, 7. + 9. * f, 40), true, 1.4, accent.opacity(0.55 * (1. - f)));
        },
    )
    .w_full()
    .h(px(28.));
    let labels = div().grid().grid_cols(4).w_full().children(steps.iter().enumerate().map(|(i, s)| {
        hei(12.5, if i == step { FontWeight::BOLD } else { FontWeight::MEDIUM })
            .text_center()
            .text_color(if i == step {
                p.ink
            } else if i < step {
                p.soft
            } else {
                p.mute
            })
            .child(s.to_string())
    }));

    // Skew gauge: the tolerance band, and a needle that eases to the measured skew.
    let skew_at = glide(format!("zga-skew-{gid}"), align.skew_percent as f32 / 100., 0.8, mo, w, cx) * beat.out(0.3, 1.1);
    let tol_at = align.tolerance_percent as f32 / 100.;
    let (good_ink, needle) = (p.good, tone);
    let gauge = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let bw = b.size.width.as_f32();
            let (cy, r) = (11., 3.);
            let bar = |w: &mut Window, a: f32, z: f32, c: Hsla| {
                if z - a > 0.5 {
                    fill_polys(w, o, &[vec![(a + r, cy - r), (z - r, cy - r), (z - r, cy + r), (a + r, cy + r)]], c);
                    dot(w, o, (a + r, cy), r, c);
                    dot(w, o, (z - r, cy), r, c);
                }
            };
            bar(w, 0., bw, track);
            bar(w, 0., (bw * tol_at).max(2. * r), good_ink.opacity(0.35));
            let x = (bw * skew_at).clamp(r, bw - r);
            if align.measured {
                bar(w, 0., x + r, needle.opacity(0.85));
                dot(w, o, (x, cy), 8., page);
                dot(w, o, (x, cy), 6., needle);
            }
            let tx = (bw * tol_at).clamp(1., bw - 1.);
            fill_polys(w, o, &[vec![(tx - 0.75, cy - 9.), (tx + 0.75, cy - 9.), (tx + 0.75, cy + 9.), (tx - 0.75, cy + 9.)]], good_ink);
        },
    )
    .flex_1()
    .min_w_0()
    .h(px(22.));
    let skew_row = div()
        .flex()
        .items_center()
        .gap(px(14.))
        .w_full()
        .child(
            hei(12.5, FontWeight::MEDIUM)
                .text_color(p.mute)
                .whitespace_nowrap()
                .child(if nz.en() { format!("Sync skew {:.0}%", align.skew_percent) } else { format!("同步偏移 {:.0}%", align.skew_percent) }),
        )
        .child(gauge);

    // Members: pick one to inspect, and trim its level against the group.
    let mut members = div().flex().flex_col().gap(px(6.)).w_full();
    for (mi, member) in g.members.iter().enumerate() {
        let picked = member.zone_id == inspected;
        let pid = format!("grp-member-inspect-{mi}");
        let (over, hv) = hover(format!("{pid}-zn-hover-{gid}"), mo, w, cx);
        let pk = glide(format!("zga-pick-{gid}-{mi}"), if picked { 1. } else { 0. }, 0.36, mo, w, cx);
        let detail = if nz.en() {
            format!(
                "{} · Delay {} · DSP {:.1} ms",
                member.output_label,
                format_downstream_delay_for(member.downstream_delay_ms.round() as u16, nz.locale),
                member.dsp_delay_ms.unwrap_or(0.)
            )
        } else {
            format!(
                "{} · 下游延迟 {} · DSP {:.1} ms",
                member.output_label,
                format_downstream_delay_for(member.downstream_delay_ms.round() as u16, nz.locale),
                member.dsp_delay_ms.unwrap_or(0.)
            )
        };
        let state_tone = if member.connected { p.good } else { p.warn };
        let accent = p.accent;
        let who = press(
            pid,
            member.name.clone(),
            true,
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(12.))
                .flex_1()
                .min_w_0()
                .child(fill())
                .child(
                    div()
                        .size(px(34.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(p.field, p.accent, pk))
                        .child(div().size(px(8.)).rounded_full().bg(mix(state_tone, p.on, pk))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(member.name.clone()))
                        .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(detail)),
                ),
            nz.act(ZonesAction::InspectGroupMember { group_id: gid.clone(), member_id: member.zone_id.clone() }),
        )
        .flex_1()
        .min_w_0()
        .aria_selected(picked)
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over));

        let sc = scrub(format!("zga-trim-{gid}-{mi}"), w, cx);
        let trim = scrubbed(&sc, f64::from(member.volume_trim), 0.01);
        let trim_el = {
            let (sc, bus, zid) = (sc.clone(), nz.a.clone(), member.zone_id.clone());
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .w(px(250.))
                .max_w_full()
                .child(
                    figure(12.5, FontWeight::SEMIBOLD)
                        .w(px(64.))
                        .text_right()
                        .text_color(p.soft)
                        .child(format!("{trim:+.1} dB")),
                )
                .child(div().flex_1().min_w_0().child(slider(
                    format!("grp-trim-sl-{gid}-{mi}"),
                    format!("grp-trim-{mi}"),
                    trim,
                    (-12., 12., 0.5),
                    0.,
                    false,
                    p,
                    mo,
                    w,
                    cx,
                    move |v, committed, w, _| {
                        scrub_change(&sc, v, committed);
                        bus.emit(&ZonesAction::SetZoneVolumeTrim { zone_id: zid.clone(), trim: v as f32 });
                        w.refresh();
                    },
                )))
        };
        members = members.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .px(px(12.))
                .py(px(10.))
                .rounded(twilight_ui::nova::rad(20.))
                .bg(mix(mix(p.field.opacity(0.), p.field, hv), p.wash, pk))
                .child(who)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(2.))
                        .child(hei(11.5, FontWeight::MEDIUM).text_color(p.mute).child(nz.t("成员微调", "Trim")))
                        .child(trim_el),
                ),
        );
    }

    let mut card = panel(p)
        .child(panel_head(
            p,
            0,
            nz.t("同步对齐", "Sync Alignment"),
            nz.t(
                "所有成员在同一时刻起播，持续测量彼此的偏差与观测不确定度",
                "All members start on the exact same schedule while continuously measuring skew and uncertainty",
            ),
            None,
        ))
        .child(div().child(badge(badge_text, tone, p)))
        .child(div().flex().flex_col().gap(px(6.)).w_full().child(rail).child(labels))
        .child(skew_row)
        .child(members);
    if let Some(err) = g.error.clone() {
        card = card.child(caution(err, p));
    }
    card.into_any_element()
}

/// Little drawings of the three transitions: a hard join, a crossfade, and a beat-matched mix.
fn mix_art(mode: &'static str, a: Hsla, b: Hsla, phase: f32, k: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bd, _, w, _| {
            let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
            let (bw, bh) = (bd.size.width.as_f32(), bd.size.height.as_f32());
            let mid = bh / 2.;
            let wave = |x: f32, seed: f32| {
                let t = x / bw * TAU * 3. + seed + phase * TAU * 0.5 * k;
                (0.55 + 0.45 * (t * 1.7).sin()) * (0.6 + 0.4 * (t * 0.6).cos())
            };
            let n = 28;
            let col = |w: &mut Window, i: usize, x0: f32, x1: f32, c: Hsla, gain: f32, seed: f32| {
                let x = x0 + (x1 - x0) * (i as f32 + 0.5) / n as f32;
                let h = (bh * 0.42 * wave(x, seed) * gain).max(1.);
                fill_polys(w, o, &[vec![(x - 1.1, mid - h), (x + 1.1, mid - h), (x + 1.1, mid + h), (x - 1.1, mid + h)]], c);
            };
            match mode {
                "off" => {
                    let cut = bw * 0.5;
                    for i in 0..n / 2 {
                        col(w, i, 0., cut - 4., a, 1., 0.);
                        col(w, i, cut + 4., bw, b, 1., 2.);
                    }
                }
                "natural" => {
                    for i in 0..n {
                        let u = (i as f32 + 0.5) / n as f32;
                        col(w, i, 0., bw, a, (1. - u).powf(0.8), 0.);
                        col(w, i, 0., bw, b.opacity(0.85), u.powf(0.8), 2.);
                    }
                }
                _ => {
                    for i in 0..n {
                        let u = (i as f32 + 0.5) / n as f32;
                        let fade = (1. - u).clamp(0., 1.);
                        col(w, i, 0., bw, a, fade.max(0.2), 0.);
                        col(w, i, 0., bw, b.opacity(0.85), (1. - fade).max(0.2), 0.8);
                    }
                    for beat_i in 0..4 {
                        let x = bw * (beat_i as f32 + 0.5) / 4.;
                        fill_polys(w, o, &[vec![(x - 0.6, 2.), (x + 0.6, 2.), (x + 0.6, bh - 2.), (x - 0.6, bh - 2.)]], a.opacity(0.35));
                    }
                }
            }
        },
    )
    .w_full()
    .h(px(40.))
    .into_any_element()
}

fn automix(nz: &Nz, g: &SyncGroupCard, mode: &str, _beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let busy = nz.m.busy;
    let modes = [
        ("off", nz.t("关闭", "Off"), nz.t("按原曲顺序衔接", "Play tracks in order")),
        ("natural", nz.t("自然", "Natural"), nz.t("柔和衔接，保留歌曲节奏", "Smooth crossfade preserving song tempo")),
        ("dj", "DJ", nz.t("节拍对齐与混音过渡", "Beat-matched mix transitions")),
    ];
    let state = if mode == "off" {
        nz.t("已关闭", "Off")
    } else if !g.playing {
        nz.t("暂停待播", "Paused")
    } else {
        match g.mix_state.as_str() {
            "mixing" => nz.t("正在过渡", "Mixing"),
            "ready" => nz.t("已就绪", "Ready"),
            "degraded" => nz.t("普通衔接", "Standard Fade"),
            "off" => nz.t("等待下一曲", "Waiting"),
            _ => nz.t("正在准备", "Preparing"),
        }
    };
    let state_tone = if mode == "off" { p.mute } else { p.accent };
    let mut tiles = div().flex().flex_wrap().gap(px(10.)).w_full();
    for (key, label, hint) in modes {
        let active = mode == key;
        let tid = format!("grp-automix-{key}");
        let (over, hv) = hover(format!("{tid}-zn-hover-{}", g.id), mo, w, cx);
        let hv = if busy { 0. } else { hv };
        let ak = glide(format!("{tid}-zn-on-{}", g.id), if active { 1. } else { 0. }, 0.4, mo, w, cx);
        let phase = drive(format!("{tid}-zn-phase-{}", g.id), 0.6 * hv.max(ak * if g.playing { 1. } else { 0.3 }), mo, w, cx);
        let (bus, gid, mk) = (nz.a.clone(), g.id.clone(), key.to_string());
        let act: Act = Rc::new(move |_: &mut Window, _: &mut App| {
            if !busy && !active {
                bus.emit(&ZonesAction::SetGroupAutoMixMode { group_id: gid.clone(), mode: mk.clone() });
            }
        });
        let (ink_a, ink_b) = (mix(p.mute, p.accent, ak.max(hv * 0.6)), mix(p.soft, p.ink, ak));
        let accent = p.accent;
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(twilight_ui::nova::rad(20.))
            .bg(mix(mix(p.field, p.hover_field(), hv), p.wash, ak))
            .child(fill())
            .when(ak > 0.01, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(twilight_ui::nova::rad(20.))
                        .border(px(2.))
                        .border_color(p.accent.opacity(ak)),
                )
            })
            .child(mix_art(key, ink_a, ink_b, phase, 1.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(hei(14., FontWeight::BOLD).text_color(p.ink).child(label))
                    .when(ak > 0.02, |d| d.child(tick_mark(p.accent, 14., ak, 2.))),
            )
            .child(hei(12., FontWeight::NORMAL).text_color(p.mute).child(hint));
        let el = press(tid, label, true, body, act)
            .flex_1()
            .min_w(px(150.))
            .aria_selected(active)
            .focus_visible(move |s| s.shadow(ring(accent)))
            .on_hover(track_hover(&over))
            .when(busy, |d| d.opacity(0.5));
        tiles = tiles.child(posed(el, 1. + 0.015 * hv, 0., -2. * hv));
    }
    let mut card = panel(p)
        .h_full()
        .child(panel_head(
            p,
            2,
            nz.t("同步组 AutoMix", "Sync Group AutoMix"),
            nz.t(
                "全组采用同一过渡，成员一起切换；更改后全组暂停",
                "Shares the same transition across members; changing pauses the group",
            ),
            Some(badge(state, state_tone, p).into_any_element()),
        ));
    if g.playing && g.mix_state == "degraded" && !g.mix_reason.is_empty() {
        card = card.child(note(format!("{} · {}", nz.t("普通衔接", "Standard Fade"), g.mix_reason), p.mute));
    }
    card.child(tiles).into_any_element()
}
