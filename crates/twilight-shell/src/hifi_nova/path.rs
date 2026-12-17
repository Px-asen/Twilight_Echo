//! 链路: whether the signal arrives untouched, the road it takes, and the switches that decide it.
use super::Ctx;
use super::kit::*;
use crate::echo::*;
use crate::hifi_signal::Switch;
use crate::view_model::{HifiStatusTone, ShellAction};
use gpui::{AnyElement, App, FontWeight, Hsla, SharedString, Window, canvas, div, prelude::*, px};
use std::f32::consts::PI;

pub(super) fn page(c: &Ctx, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let mut out = vec![verdict(c, w, cx), flow(c, w, cx)];
    out.extend(unity(c, w, cx));
    out.push(telemetry(c));
    out.push(engine(c, w, cx));
    out.push(links(c, w, cx));
    out
}

#[derive(Clone, Copy, PartialEq, Hash)]
enum Verdict {
    Idle,
    Released,
    Reading,
    Perfect,
    Short,
}

fn strip_reason<'a>(reason: &'a str) -> &'a str {
    reason
        .strip_prefix("未达成：")
        .or_else(|| reason.strip_prefix("Not achieved: "))
        .unwrap_or(reason)
}

/// Chip names in the console's language; English stays as the engine reports it.
fn chip_label(en: bool, label: &str) -> String {
    const NAMES: [(&str, &str); 14] = [
        ("Native DSD Candidate", "原生 DSD 候选"),
        ("Native DSD Unproven", "原生 DSD 未验证"),
        ("Native DSD Mismatch", "原生 DSD 不匹配"),
        ("Native DSD Proven", "原生 DSD 已验证"),
        ("Native DSD Unsupported", "原生 DSD 不支持"),
        ("Source Exact", "源完整"),
        ("Output Perfect", "输出直通"),
        ("Resampled", "已重采样"),
        ("DSP", "音效处理中"),
        ("Exclusive", "独占"),
        ("Shared", "共享模式"),
        ("Hog", "Hog 独占"),
        ("Direct", "直连"),
        ("Plugin", "插件输出"),
    ];
    if en {
        return label.to_owned();
    }
    for (key, name) in NAMES {
        if let Some(rest) = label.strip_prefix(key)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return format!("{name}{rest}");
        }
    }
    label.to_owned()
}

fn verdict(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (h, s, p) = (c.h, &c.h.signal, &c.p);
    let state = if !c.play.present {
        Verdict::Idle
    } else if h.output_released {
        Verdict::Released
    } else if !s.present {
        Verdict::Reading
    } else if s.source_exact && s.output_perfect {
        Verdict::Perfect
    } else {
        Verdict::Short
    };
    let reason = strip_reason(&s.reason);
    let (title, sub, tone): (&str, String, Hsla) = match state {
        Verdict::Idle => (
            c.t("等待信号", "Waiting for signal"),
            c.t("开始播放后，这里会逐级说明信号如何抵达设备。", "Once music plays, every step to your device is shown here.").into(),
            p.mute,
        ),
        Verdict::Released => (
            c.t("设备已释放", "Device released"),
            c.t("继续播放时会重新获取音频设备。", "The audio device is reacquired when playback resumes.").into(),
            p.mute,
        ),
        Verdict::Reading => (
            c.t("正在读取链路", "Reading the chain"),
            c.t("正在向音频引擎确认当前输出状态…", "Asking the engine how the output is set up…").into(),
            p.accent,
        ),
        Verdict::Perfect => (
            c.t("比特完美", "Bit-perfect"),
            c.t("样本未经改写，原样抵达输出设备。", "Samples reach the device exactly as decoded.").into(),
            p.good,
        ),
        Verdict::Short => (
            c.t("未达成比特完美", "Not bit-perfect"),
            if reason.is_empty() {
                c.t("链路中有环节改写了样本。", "Something in the chain rewrites the samples.").into()
            } else {
                reason.to_owned()
            },
            p.warn,
        ),
    };
    let since = run("hifi-nova-verdict", signature(state), w, cx);
    let beat = c.mo.beat(Some(since));
    let spin = drive("hifi-nova-verdict-spin", if state == Verdict::Reading { 1.6 } else { 0.12 * c.amp }, &c.mo, w, cx);
    let emblem: AnyElement = match state {
        Verdict::Perfect => tick_mark(p.good, 30., beat.out(0.12, 0.7), 3.2).into_any_element(),
        Verdict::Short => bang(p.warn, p.page, 30., beat.out(0.1, 0.6)).into_any_element(),
        _ => hollow(tone, 30., spin, 2.4).into_any_element(),
    };
    let pop = back(beat.lin(0., 0.55));
    let tinted = matches!(state, Verdict::Perfect | Verdict::Short);

    let (hint_bg, hint_fg) = p.hint_colors();
    let chips = div().flex().flex_wrap().gap(px(6.)).children(c.h.chips.iter().enumerate().map(|(i, chip)| {
        let tone = match chip.tone {
            HifiStatusTone::Success => p.good,
            HifiStatusTone::Warning => p.warn,
            HifiStatusTone::Muted => p.mute,
        };
        let hint: SharedString = chip.tooltip.clone().unwrap_or_else(|| chip.label.clone()).into();
        let k = beat.out(0.18 + i as f32 * 0.05, 0.5);
        rise(
            badge(chip_label(c.en(), &chip.label), tone, p).id(("signal-chip", i)).tooltip(move |_, cx| {
                cx.new(|_| Hint { text: hint.clone(), bg: hint_bg, fg: hint_fg }).into()
            }),
            k,
            6.,
        )
    }));

    card(p)
        .when(tinted, |d| d.bg(p.tint(tone)))
        .gap(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(posed(
                    div()
                        .size(px(56.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if tinted { p.lift } else { p.tint(tone) })
                        .child(emblem),
                    0.7 + 0.3 * pop,
                    0.,
                    0.,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(hei(20., FontWeight::BOLD).text_color(if tinted { mix(tone, p.ink, 0.25) } else { p.ink }).child(title))
                        .child(note(sub, p.soft)),
                ),
        )
        .when(!c.h.chips.is_empty(), |d| d.child(chips))
        .when(!s.explanation.is_empty(), |d| d.child(note(s.explanation.clone(), p.soft)))
        .when(!s.fix.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(22.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on)
                            .child(hei(11.5, FontWeight::BOLD).child(c.t("建议", "Fix"))),
                    )
                    .child(note(s.fix.clone(), p.ink).flex_1().min_w_0()),
            )
        })
        .when(!s.raw.is_empty(), |d| d.child(note(s.raw.clone(), p.mute).text_size(px(11.5)).truncate()))
        .into_any_element()
}

/// Three stations and the flow between them.
fn flow(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (h, s, p) = (c.h, &c.h.signal, &c.p);
    let live = c.play.present;
    let depth = if h.bit_depth == 0 { "—".to_owned() } else { format!("{} bit", h.bit_depth) };
    let codec = if h.codec.is_empty() { "—" } else { h.codec.as_str() };
    let (dsp_val, dsp_tone) = if s.dsd_passthrough {
        (c.t("直通旁路", "Bypassed"), p.good)
    } else if s.engaged {
        (c.t("处理中", "Processing"), p.warn)
    } else if s.dsp {
        (c.t("待命", "Standby"), p.accent)
    } else {
        (c.t("旁路", "Bypassed"), p.good)
    };
    let (backend, mode) = s.out_node.split_once(" · ").unwrap_or((s.out_node.as_str(), ""));
    let backend = if backend == "OUTPUT" || backend.is_empty() { c.t("输出", "Output") } else { backend };
    let mode = match mode {
        "RELEASED" => c.t("已释放", "Released"),
        "EXCLUSIVE" => c.t("独占", "Exclusive"),
        "SHARED" => c.t("共享", "Shared"),
        _ => "",
    };
    let out_val = if mode.is_empty() { backend.to_owned() } else { format!("{backend} · {mode}") };
    let out_tone = if !live {
        p.mute
    } else if s.reason.is_empty() {
        p.good
    } else {
        p.warn
    };
    let stations = [
        (c.t("音源", "Source"), format!("{codec} · {depth}"), if live { p.good } else { p.mute }, 0usize),
        (c.t("处理", "DSP"), dsp_val.to_owned(), if live { dsp_tone } else { p.mute }, 1),
        (c.t("输出", "Output"), out_val, out_tone, 2),
    ];
    let phase = drive("hifi-nova-flow", 0.8 * c.amp, &c.mo, w, cx);
    let mut row = div().flex().items_center().w_full();
    for (i, (name, value, tone, kind)) in stations.into_iter().enumerate() {
        if i > 0 {
            let (accent, mute, amp) = (p.accent, p.mute, c.amp);
            row = row.child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                        let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
                        for n in 0..3 {
                            let still = (n as f32 + 0.5) / 3.;
                            let moving = (n as f32 / 3. + phase).fract();
                            let u = still + (moving - still) * amp;
                            let a = (u * PI).sin();
                            dot(w, o, (2. + u * (bw - 4.), bh / 2.), 2.1, mix(mute.opacity(0.5), accent.opacity(a), amp));
                        }
                    },
                )
                .w(px(18.))
                .h(px(10.))
                .flex_shrink_0(),
            );
        }
        let k = c.beat.out(0.16 + i as f32 * 0.08, 0.55);
        row = row.child(rise(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(twilight_ui::nova::rad(18.))
                .bg(p.field)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(mark(kind, tone, 9.))
                        .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(name)),
                )
                .child(hei(13., FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(value)),
            k,
            8.,
        ));
    }

    let parts: Vec<&str> = h.output_chain_summary.split(" -> ").collect();
    let chain: Option<AnyElement> = if parts.len() == 5 {
        let labels = if c.en() {
            ["Source", "Decode", "Backend", "Output", "Verdict"]
        } else {
            ["音源", "解码", "后端", "输出格式", "结论"]
        };
        let perfect = parts[4] == "Bit Perfect";
        let mut list = div().flex().flex_col().w_full();
        for (i, (label, raw)) in labels.into_iter().zip(parts.iter()).enumerate() {
            let last = i == 4;
            let value = if c.en() {
                (*raw).to_owned()
            } else if *raw == "Backend pending" {
                "后端待定".into()
            } else if last {
                if perfect {
                    "比特完美".into()
                } else if let Some(why) = raw.strip_prefix("Not Bit Perfect (").and_then(|r| r.strip_suffix(')')) {
                    format!("未达成（{why}）")
                } else if *raw == "Not Bit Perfect" {
                    "未达成".into()
                } else {
                    (*raw).to_owned()
                }
            } else {
                (*raw).to_owned()
            };
            let tone = if last { if perfect { p.good } else { p.warn } } else { p.accent };
            let k = c.beat.lin(0.3 + i as f32 * 0.07, 0.5);
            let line = c.beat.out(0.36 + i as f32 * 0.07, 0.5);
            list = list.child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(12.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .pt(px(4.))
                            .child(posed(
                                div()
                                    .size(px(if last { 12. } else { 10. }))
                                    .rounded_full()
                                    .when(last, |d| d.bg(tone))
                                    .when(!last, |d| d.border(px(2.5)).border_color(tone)),
                                back(k).max(0.01),
                                0.,
                                0.,
                            ))
                            .when(!last, |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .w(px(2.))
                                        .mt(px(3.))
                                        .rounded_full()
                                        .bg(mix(p.hair, p.accent, 0.3).opacity(line)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .pb(px(if last { 0. } else { 12. }))
                            .opacity(0.3 + 0.7 * expo(k))
                            .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(label))
                            .child(
                                hei(13.5, if last { FontWeight::BOLD } else { FontWeight::MEDIUM })
                                    .text_color(if last { mix(tone, p.ink, 0.2) } else { p.ink })
                                    .child(value),
                            ),
                    ),
            );
        }
        Some(div().w_full().p(px(14.)).rounded(twilight_ui::nova::rad(18.)).bg(p.field).child(list).into_any_element())
    } else if !h.output_chain_summary.is_empty() {
        Some(note(h.output_chain_summary.clone(), p.soft).into_any_element())
    } else {
        None
    };

    card(p)
        .child(head(1, c.t("信号流", "Signal flow"), Some(meta(c.t("实时链路", "Live"), p)), p))
        .child(row)
        .children(chain)
        .into_any_element()
}

/// Software volume below 100% rewrites every sample; one press restores unity.
fn unity(c: &Ctx, w: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let (s, p) = (&c.h.signal, &c.p);
    let vol = c.play.volume;
    let unity = vol >= 0.999;
    if unity && s.reason_code != "volume_not_unity" {
        return None;
    }
    let pct = (vol * 100.).round() as i32;
    let why = if s.reason_code == "volume_not_unity" {
        c.t("软件音量不是 100%，比特完美需要满音量直通。", "Software volume is not 100%; bit-perfect requires Unity").to_owned()
    } else if c.en() {
        format!("Current {pct}%; default 70% protects hearing; bit-perfect requires Unity (100%)")
    } else {
        format!("当前 {pct}%；默认 70% 保护听感；比特完美需要满音量（100%）。")
    };
    let fill = glide("hifi-nova-unity-fill", vol.clamp(0., 1.), 0.5, &c.mo, w, cx) * c.beat.out(0.2, 0.8);
    let button = pill(
        "hifi-unity-cta",
        c.t("设为 100%", "Set to 100%"),
        Pill::Solid,
        !unity,
        c.send(ShellAction::SetVolumeUnity),
        p,
        &c.mo,
        w,
        cx,
    );
    Some(
        card(p)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(44.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(p.tint(p.warn))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(speaker(p.warn, 22., 2, fill)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(hei(15.5, FontWeight::BOLD).text_color(p.ink).child(c.t("满音量直通", "Unity volume")))
                            .child(note(why, p.soft)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(figure(twilight_ui::nova::title(22.), FontWeight::BOLD).text_color(p.ink).child(format!("{pct}%")))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h(px(8.))
                            .rounded_full()
                            .bg(p.track())
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(gpui::relative(fill))
                                    .rounded_full()
                                    .bg(p.warn),
                            ),
                    )
                    .child(button),
            )
            .into_any_element(),
    )
}

fn latency(s: &str) -> Option<(f32, f32, String, Option<String>)> {
    let mut it = s.split(" · ");
    let ms = |part: Option<&str>, key: &str| -> Option<f32> {
        part?.strip_prefix(key)?.strip_suffix(" ms")?.trim().parse().ok()
    };
    let buffer = ms(it.next(), "Buffer ")?;
    let driver = ms(it.next(), "Driver ")?;
    let total = it.next()?.strip_prefix("Total ")?.strip_suffix(" ms")?.to_owned();
    let frames = it.next().and_then(|f| f.strip_suffix(" frames")).map(str::to_owned);
    Some((buffer, driver, total, frames))
}

const COUNTERS: [&str; 6] = ["Underrun", "Drop", "Restart", "Lost", "Recovery", "Xrun"];

fn diagnostics(s: &str) -> (Vec<(&str, u64)>, String) {
    let (mut counts, mut rest) = (vec![], vec![]);
    for part in s.split(" · ") {
        if rest.is_empty()
            && let Some((k, v)) = part.rsplit_once(' ')
            && COUNTERS.contains(&k)
            && let Ok(n) = v.parse::<u64>()
        {
            counts.push((k, n));
            continue;
        }
        if !part.trim().is_empty() {
            rest.push(part);
        }
    }
    (counts, rest.join(" · "))
}

fn counter_label(en: bool, key: &str) -> &'static str {
    match (key, en) {
        ("Underrun", false) => "欠载",
        ("Drop", false) => "丢弃",
        ("Restart", false) => "驱动重启",
        ("Lost", false) => "设备丢失",
        ("Recovery", false) => "自动恢复",
        ("Xrun", false) => "断流",
        ("Underrun", true) => "Underruns",
        ("Drop", true) => "Drops",
        ("Restart", true) => "Restarts",
        ("Lost", true) => "Device lost",
        ("Recovery", true) => "Recoveries",
        _ => "Xruns",
    }
}

fn telemetry(c: &Ctx) -> AnyElement {
    let (h, s, p) = (c.h, &c.h.signal, &c.p);
    let mut body = card(p).child(head(2, c.t("延迟与诊断", "Latency"), Some(meta(c.t("本次会话", "This session"), p)), p));
    if let Some((buffer, driver, total, frames)) = latency(&h.output_latency_text) {
        let sum = (buffer + driver).max(1e-3);
        let k = c.beat.out(0.25, 0.9);
        let legend = |color: Hsla, label: &str, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(div().size(px(8.)).rounded_full().bg(color))
                .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(label.to_owned()))
                .child(figure(12.5, FontWeight::SEMIBOLD).text_color(p.ink).child(value))
        };
        let driver_tone = mix(p.accent, p.page, 0.5);
        body = body
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(c.t("总延迟", "Total")))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(5.))
                                    .child(figure(twilight_ui::nova::title(40.), FontWeight::BOLD).text_color(p.ink).child(total))
                                    .child(hei(14., FontWeight::SEMIBOLD).text_color(p.mute).child(c.t("毫秒", "ms"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(4.))
                            .child(legend(p.accent, c.t("缓冲", "Buffer"), format!("{buffer:.1} ms")))
                            .child(legend(driver_tone, c.t("驱动", "Driver"), format!("{driver:.1} ms")))
                            .children(frames.map(|f| {
                                hei(12., FontWeight::MEDIUM)
                                    .text_color(p.mute)
                                    .child(if c.en() { format!("{f} frames") } else { format!("{f} 帧") })
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(3.))
                    .w_full()
                    .h(px(10.))
                    .child(div().h_full().rounded_full().bg(p.accent).w(gpui::relative(buffer / sum * k * 0.995)))
                    .child(div().h_full().rounded_full().bg(driver_tone).w(gpui::relative(driver / sum * k * 0.995))),
            );
    } else if !h.output_latency_text.is_empty() {
        body = body.child(note(h.output_latency_text.clone(), p.soft));
    }
    let (counts, rest) = diagnostics(&s.diagnostics);
    if !counts.is_empty() {
        let mut grid = div().flex().flex_col().gap(px(8.));
        for chunk in counts.chunks(3) {
            let mut line = div().flex().gap(px(8.));
            for (key, n) in chunk {
                let alarm = *n > 0 && *key != "Recovery";
                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(twilight_ui::nova::rad(16.))
                        .bg(if alarm { p.tint(p.warn) } else { p.field })
                        .child(
                            figure(twilight_ui::nova::title(22.), FontWeight::BOLD)
                                .text_color(if alarm { p.warn } else if *n > 0 { p.accent } else { p.ink })
                                .child(n.to_string()),
                        )
                        .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).truncate().child(counter_label(c.en(), key))),
                );
            }
            for _ in chunk.len()..3 {
                line = line.child(div().flex_1());
            }
            grid = grid.child(line);
        }
        body = body.child(grid);
    } else if !s.diagnostics.is_empty() {
        body = body.child(note(s.diagnostics.clone(), p.soft));
    }
    if !rest.is_empty() {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(faders(p.accent, 16.))
                .child(note(rest, p.soft).flex_1().min_w_0()),
        );
    }
    body.when(!s.dsd.is_empty(), |d| d.child(note(s.dsd.clone(), p.mute))).into_any_element()
}

/// Four engine switches as tiles; a switched-on tile fills with the accent.
fn engine(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (h, s, p) = (c.h, &c.h.signal, &c.p);
    let items = [
        ("signal-exclusive", c.t("独占模式", "Exclusive"), Switch::Exclusive, s.exclusive, s.exclusive_available, 0usize),
        ("signal-gapless", c.t("无缝播放", "Gapless"), Switch::Gapless, s.gapless, true, 1),
        ("signal-clip", c.t("削波保护", "Clip Guard"), Switch::ClipGuard, s.clip_guard, true, 2),
        ("signal-dsp", c.t("音效总开关", "Master DSP"), Switch::Dsp, s.dsp, true, 3),
    ];
    let mut tiles: Vec<AnyElement> = vec![];
    for (id, title, key, on, available, kind) in items {
        let enabled = available && !s.pending && h.tools_enabled;
        let k = glide(format!("{id}-nova-on"), if on { 1. } else { 0. }, 0.42, &c.mo, w, cx);
        let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let fg = mix(p.ink, p.on, k);
        let sub = if !available {
            c.t("当前设备不可用", "Unavailable")
        } else if on {
            c.t("已开启", "On")
        } else {
            c.t("已关闭", "Off")
        };
        let accent = p.accent;
        let tile = press(
            id,
            title,
            enabled,
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .p(px(14.))
                .rounded(twilight_ui::nova::rad(20.))
                .bg(mix(mix(p.field, p.hover_field(), hv), p.accent, k))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(mark(kind, mix(p.accent, p.on, k), 12.))
                        .child(
                            div()
                                .size(px(10.))
                                .rounded_full()
                                .border(px(2.))
                                .border_color(mix(p.mute, p.on, k))
                                .when(on, |d| d.bg(p.on)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(hei(14.5, FontWeight::BOLD).text_color(fg).truncate().child(title))
                        .child(hei(12., FontWeight::MEDIUM).text_color(fg.opacity(0.66)).truncate().child(sub)),
                ),
            c.send(ShellAction::SignalSwitch(key, !on)),
        )
        .flex_1()
        .min_w_0()
        .aria_selected(on)
        .focus_visible(move |st| st.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(!enabled, |d| d.opacity(0.5));
        tiles.push(posed(tile, 1. + 0.025 * hv, 0., -1.5 * hv));
    }
    let mut tiles = tiles.into_iter();
    let mut grid = div().flex().flex_col().gap(px(8.));
    for _ in 0..2 {
        grid = grid.child(div().flex().gap(px(8.)).children(tiles.next()).children(tiles.next()));
    }
    let mut chips = div().flex().flex_wrap().items_center().gap(px(6.));
    if s.gapless {
        for (yes, label, tone) in [
            (h.gapless_active, c.t("已激活", "Active"), p.good),
            (s.preload, c.t("已预载", "Preloaded"), p.good),
            (!s.gapless_reason.is_empty(), c.t("受阻", "Blocked"), p.warn),
        ] {
            if yes {
                chips = chips.child(badge(label, tone, p));
            }
        }
    }
    card(p)
        .child(head(3, c.t("引擎开关", "Engine"), None, p))
        .child(grid)
        .child(chips.when(!s.gapless_status.is_empty(), |d| d.child(note(s.gapless_status.clone(), p.soft))))
        .child(note(
            c.t(
                "同格式专辑连续播放时尝试无缝衔接；开启交叉淡入会关闭真正的无缝播放。",
                "Attempts seamless transitions for matching-format albums; crossfade disables true gapless",
            ),
            p.mute,
        ))
        .when(!s.error.is_empty(), |d| d.child(caution(s.error.clone(), p)))
        .into_any_element()
}

fn links(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &c.p;
    let rows = [
        ("signal-settings", 0, c.t("播放设置", "Playback Settings"), c.t("输出 · 缓存", "Output · Cache"), ShellAction::OpenPlaybackSettings),
        ("signal-eq", 1, c.t("均衡器", "Equalizer"), c.t("完整均衡器页面", "Full EQ Page"), ShellAction::OpenEqualizer),
        ("signal-workbench", 2, c.t("音效工作台", "DSP Workbench"), c.t("空间 · 解码", "Spatial · Decode"), ShellAction::OpenDspSettings),
    ];
    let mut list = div().flex().flex_col().gap(px(2.)).mx(px(-8.)).my(px(-6.));
    for (id, kind, title, sub, action) in rows {
        list = list.child(link(id, kind, title, sub, true, c.send(action), p, &c.mo, w, cx));
    }
    card(p).child(list).into_any_element()
}
