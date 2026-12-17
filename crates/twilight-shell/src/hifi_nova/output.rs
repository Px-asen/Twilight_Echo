//! 输出: where the signal goes and how the engine hands it over.
use super::Ctx;
use super::kit::*;
use crate::echo::*;
use crate::hifi_output::{Action, Field, device_name, spec};
use crate::hifi_signal::Switch;
use crate::view_model::ShellAction;
use gpui::{AnyElement, AnyView, App, FontWeight, Hsla, SharedString, Window, div, prelude::*, px};
use std::{f32::consts::TAU, rc::Rc};

pub(super) fn page(c: &Ctx, extras: Option<AnyView>, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let mut out = vec![];
    if let Some(view) = extras {
        out.push(div().w_full().child(view).into_any_element());
    }
    out.push(backend(c, w, cx));
    out.push(devices(c, w, cx));
    out.push(engine(c, w, cx));
    out.push(stage(c, w, cx));
    out
}

fn enabled(c: &Ctx) -> bool {
    let d = &c.h.output;
    d.loaded && !d.busy && c.h.tools_enabled
}

/// Two outputs on one track; the accent puck slides to the chosen one.
fn backend(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.output, &c.p);
    let on = enabled(c);
    let items = [
        ("wasapi", c.t("系统音频输出", "System Audio"), "WASAPI", 0usize),
        ("asio", c.t("专业声卡输出", "Pro ASIO"), "ASIO", 2),
    ];
    let index = items.iter().position(|i| i.0 == d.backend);
    let at = glide("output-backend-nova-puck", index.unwrap_or(0) as f32, 0.46, &c.mo, w, cx);
    let shown = glide("output-backend-nova-shown", if index.is_some() { 1. } else { 0. }, 0.3, &c.mo, w, cx);
    let seg = ((c.inner - 15.) / 2.).max(0.);
    let stretch = (at.fract() * std::f32::consts::PI).sin() * 18.;
    let mut track = div().relative().flex().w_full().p(px(5.)).gap(px(5.)).rounded(twilight_ui::nova::rad(22.)).bg(p.field);
    track = track.child(
        div()
            .absolute()
            .top(px(5.))
            .bottom(px(5.))
            .left(px(5. + at * (seg + 5.) - stretch * 0.5))
            .w(px(seg + stretch))
            .rounded(twilight_ui::nova::rad(17.))
            .bg(p.accent)
            .opacity(shown),
    );
    for (i, (key, title, sub, kind)) in items.into_iter().enumerate() {
        let cover = (1. - (at - i as f32).abs()).clamp(0., 1.) * shown;
        let (over, hv) = hover(format!("output-backend-{key}-nova-hover"), &c.mo, w, cx);
        let hv = if on { hv * (1. - cover) } else { 0. };
        let fg = mix(p.ink, p.on, cover);
        let accent = p.accent;
        track = track.child(
            press(
                format!("output-backend-{key}"),
                title,
                on,
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(twilight_ui::nova::rad(17.))
                    .bg(p.hover_field().opacity(hv))
                    .child(mark(kind, mix(p.accent, p.on, cover), 11.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(hei(13.5, FontWeight::BOLD).text_color(fg).truncate().child(title))
                            .child(figure(11., FontWeight::MEDIUM).text_color(fg.opacity(0.62)).child(sub)),
                    ),
                c.send(ShellAction::HifiOutput(Action::Set(Field::Backend, key.into()))),
            )
            .flex_1()
            .min_w_0()
            .aria_selected(index == Some(i))
            .focus_visible(move |s| s.shadow(ring(accent)))
            .on_hover(track_hover(&over))
            .when(!on, |el| el.opacity(0.55)),
        );
    }
    card(p)
        .child(head(0, c.t("输出方式", "Backend"), Some(meta(c.t("驱动通道", "Driver path"), p)), p))
        .child(track)
        .into_any_element()
}

fn devices(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.output, &c.p);
    let on = enabled(c);
    let spin = drive("output-refresh-nova-spin", if d.busy { 1.1 } else { 0. }, &c.mo, w, cx);
    let (over, hv) = hover("output-refresh-nova-hover", &c.mo, w, cx);
    let hv = if d.busy { 0. } else { hv };
    let accent = p.accent;
    let refresh = posed(
        press(
            "output-refresh",
            c.t("刷新", "Refresh"),
            !d.busy,
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .pl(px(10.))
                .pr(px(12.))
                .rounded_full()
                .bg(mix(p.wash, p.accent, hv))
                .child(retry(mix(p.accent, p.on, hv), 14., spin * TAU + hv * 0.6))
                .child(
                    hei(12.5, FontWeight::SEMIBOLD)
                        .text_color(mix(p.accent, p.on, hv))
                        .child(if d.busy { c.t("读取中", "Reading") } else { c.t("刷新", "Refresh") }),
                ),
            c.send(ShellAction::HifiOutput(Action::Refresh)),
        )
        .flex_shrink_0()
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(d.busy, |el| el.opacity(0.7)),
        1. + 0.04 * hv,
        0.,
        0.,
    );

    let mut list = div().flex().flex_col().gap(px(6.));
    for (i, item) in d.devices.iter().enumerate() {
        let id = format!("output-device-{i}");
        let sel = item.id == d.device;
        let k = glide(format!("{id}-nova-on"), if sel { 1. } else { 0. }, 0.36, &c.mo, w, cx);
        let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
        let hv = if on { hv * (1. - k) } else { 0. };
        let name = device_name(c.locale, item).to_owned();
        let asio = item.backend == "asio";
        let icon: AnyElement = if asio {
            faders(mix(p.accent, p.on, k), 15.).into_any_element()
        } else {
            speaker(mix(p.accent, p.on, k), 17., 2, 0.4 + 0.6 * k).into_any_element()
        };
        let ki = c.beat.out(0.12 + i as f32 * 0.04, 0.5);
        let row = press(
            SharedString::from(id),
            name.clone(),
            on,
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(11.))
                .rounded(twilight_ui::nova::rad(18.))
                .bg(mix(mix(p.field, p.hover_field(), hv), p.solid, k))
                .child(
                    div()
                        .size(px(38.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(p.lift, p.accent, k))
                        .child(icon),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            hei(13.5, FontWeight::SEMIBOLD)
                                .text_color(mix(p.ink, mix(p.accent, p.ink, 0.25), k))
                                .truncate()
                                .child(name),
                        )
                        .child(hei(11.5, FontWeight::NORMAL).text_color(p.mute).truncate().child(spec(c.locale, item))),
                )
                .when(sel, |r| r.child(tick_mark(p.accent, 16., k, 2.))),
            c.send(ShellAction::HifiOutput(Action::Set(Field::Device, item.id.clone()))),
        )
        .aria_selected(sel)
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(!on, |el| el.opacity(0.6));
        list = list.child(rise(div().w_full().child(posed(row, 1., 2. * hv, 0.)), ki, 8.));
    }

    let footer: Option<AnyElement> = if let Some(dev) = d.devices.iter().find(|v| v.id == d.device).or(d.devices.first()) {
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().size(px(6.)).rounded_full().bg(if c.play.playing { p.good } else { p.mute }))
                .child(
                    hei(12., FontWeight::MEDIUM)
                        .text_color(p.mute)
                        .truncate()
                        .child(format!("{} · {}", c.t("当前设备", "Active Device"), device_name(c.locale, dev))),
                )
                .into_any_element(),
        )
    } else if !d.loaded && d.error.is_empty() {
        Some(note(c.t("正在读取音频设备…", "Reading audio devices…"), p.mute).into_any_element())
    } else {
        None
    };

    card(p)
        .child(head(1, c.t("输出设备", "Devices"), Some(refresh), p))
        .when(!d.devices.is_empty(), |el| el.child(list))
        .children(footer)
        .when(!d.error.is_empty(), |el| el.child(caution(d.error.clone(), p)))
        .into_any_element()
}

type Opts = &'static [(&'static str, &'static str, &'static str)];

const BUFFER: Opts = &[
    ("0", "自动", "Auto"),
    ("64", "64", "64"),
    ("128", "128", "128"),
    ("256", "256", "256"),
    ("512", "512", "512"),
    ("1024", "1024", "1024"),
    ("2048", "2048", "2048"),
    ("4096", "4096", "4096"),
    ("8192", "8192", "8192"),
    ("16384", "16384", "16384"),
    ("32768", "32768", "32768"),
];
const ROUTING: Opts = &[
    ("auto", "自动", "Auto"),
    ("stereo", "立体声", "Stereo"),
    ("stereo-to-5.1", "2.0 → 5.1", "2.0 → 5.1"),
    ("stereo-to-7.1", "2.0 → 7.1", "2.0 → 7.1"),
    ("mono-to-stereo", "单声道 → 立体声", "Mono → Stereo"),
    ("mono-to-multichannel", "单声道 → 多声道", "Mono → Multi"),
];
const PCM_DSD: Opts = &[("off", "关闭", "Off"), ("dsd64", "DSD64", "DSD64"), ("dsd128", "DSD128", "DSD128"), ("dsd256", "DSD256", "DSD256")];
const DSD: Opts = &[("auto", "自动", "Auto"), ("pcm", "PCM", "PCM"), ("dop", "DoP", "DoP"), ("native", "原生", "Native")];
const POLICY: Opts = &[
    ("pcm-fallback", "回退到 PCM", "PCM fallback"),
    ("exact", "精确采样率", "Exact rate"),
    ("downrate", "DSD 降速", "DSD downrate"),
];
const TARGET: Opts = &[
    ("device", "跟随设备", "Device"),
    ("44100", "44.1 kHz", "44.1 kHz"),
    ("48000", "48 kHz", "48 kHz"),
    ("88200", "88.2 kHz", "88.2 kHz"),
    ("96000", "96 kHz", "96 kHz"),
    ("176400", "176.4 kHz", "176.4 kHz"),
    ("192000", "192 kHz", "192 kHz"),
];
const QUALITY: Opts = &[
    ("native", "原生", "Native"),
    ("high", "高", "High"),
    ("ultra", "超高", "Ultra"),
    ("soxrHq", "SoX HQ（需运行时验证）", "SoX HQ (Runtime Verified)"),
    ("soxrVhq", "SoX VHQ（需运行时验证）", "SoX VHQ (Runtime Verified)"),
];
const DITHER: Opts = &[
    ("off", "关闭", "Off"),
    ("tpdf", "TPDF", "TPDF"),
    ("highpassTpdf", "高通 TPDF", "High-pass TPDF"),
    ("noiseShaped", "噪声整形", "Noise-shaped"),
];

/// One output select. The menus share a slot so only one is ever open.
fn select(c: &Ctx, id: &'static str, label: &str, field: Field, value: &str, opts: Opts, w: &mut Window, cx: &mut App) -> AnyElement {
    let d = &c.h.output;
    let slot = w.use_keyed_state("hifi-output-menu", cx, |_, _| None::<&'static str>);
    let open = *slot.read(cx) == Some(id);
    let en = c.en();
    let toggle_slot = slot.clone();
    let toggle: Toggle = Rc::new(move |b, w, cx| {
        toggle_slot.update(cx, |s, _| *s = b.then_some(id));
        w.refresh();
    });
    let actions = c.actions.clone();
    let choose: Choose = Rc::new(move |s, w, cx| {
        slot.update(cx, |v, _| *v = None);
        w.refresh();
        actions.dispatch(&ShellAction::HifiOutput(Action::Set(field, s.to_string())));
    });
    pick(
        PickSpec {
            id,
            label,
            value,
            options: opts.iter().map(|(k, zh, e)| ((*k).to_owned(), (if en { *e } else { *zh }).to_owned())).collect(),
            disabled: !d.loaded || d.busy,
            open,
        },
        toggle,
        choose,
        &c.p,
        &c.mo,
        w,
        cx,
    )
    .into_any_element()
}

fn engine(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (h, d, p) = (c.h, &c.h.output, &c.p);
    let on = enabled(c);
    let s = &h.signal;
    let exclusive = switch_row(
        "output-exclusive",
        c.t("独占模式", "Exclusive"),
        if s.exclusive_available {
            c.t("绕过系统混音，直接占用设备", "Bypass the system mixer")
        } else {
            c.t("当前设备不支持独占", "Not available on this device")
        },
        s.exclusive,
        on && s.exclusive_available && !s.pending,
        c.send(ShellAction::SignalSwitch(Switch::Exclusive, !s.exclusive)),
        p,
        &c.mo,
        w,
        cx,
    );
    let gapless = switch_row(
        "output-gapless",
        c.t("无缝播放", "Gapless"),
        c.t("曲目之间不留空隙", "No silence between tracks"),
        s.gapless,
        on && !s.pending,
        c.send(ShellAction::SignalSwitch(Switch::Gapless, !s.gapless)),
        p,
        &c.mo,
        w,
        cx,
    );

    let drag = w.use_keyed_state("output-crossfade-drag", cx, |_, _| None::<f64>);
    let val = drag.read(cx).unwrap_or(d.crossfade);
    let actions = c.actions.clone();
    let fader = slider("output-crossfade", "output-crossfade-track", val, (0., 12., 0.5), 0., !on, p, &c.mo, w, cx, move |v, end, w, cx| {
        drag.update(cx, |s, _| *s = if end { None } else { Some(v) });
        w.refresh();
        if end {
            actions.dispatch(&ShellAction::HifiOutput(Action::Set(Field::Crossfade, v.to_string())));
        }
    });
    let shown = if val <= 0. {
        (c.t("关闭", "Off").to_owned(), String::new())
    } else {
        (format!("{val:.1}"), c.t("秒", "s").to_owned())
    };
    let crossfade = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(14.))
        .pt(px(12.))
        .pb(px(8.))
        .rounded(twilight_ui::nova::rad(18.))
        .bg(p.field)
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).child(c.t("交叉淡入", "Crossfade")))
                        .child(hei(12., FontWeight::NORMAL).text_color(p.mute).child(c.t("开启后会关闭真正的无缝播放", "Disables true gapless"))),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(3.))
                        .child(figure(twilight_ui::nova::title(24.), FontWeight::BOLD).text_color(if val > 0. { p.accent } else { p.mute }).child(shown.0))
                        .child(hei(12., FontWeight::SEMIBOLD).text_color(p.mute).child(shown.1)),
                ),
        )
        .child(fader);

    let grid = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .gap(px(10.))
                .child(select(c, "output-buffer", c.t("缓冲大小", "Buffer"), Field::Buffer, &d.buffer, BUFFER, w, cx))
                .child(select(c, "output-routing", c.t("声道路由", "Routing"), Field::Routing, &d.routing, ROUTING, w, cx)),
        )
        .child(select(c, "output-pcm-dsd", c.t("PCM 转 DSD", "PCM → DSD"), Field::PcmToDsd, &d.pcm_to_dsd, PCM_DSD, w, cx))
        .child(
            div()
                .flex()
                .gap(px(10.))
                .child(select(c, "output-dsd", c.t("DSD 输出方式", "DSD Mode"), Field::Dsd, &d.dsd, DSD, w, cx))
                .child(select(c, "output-dsd-policy", c.t("DSD 采样率策略", "DSD Rate Policy"), Field::Policy, &d.policy, POLICY, w, cx)),
        );

    card(p)
        .child(head(2, c.t("播放参数", "Engine"), Some(meta(c.t("缓冲 · 路由 · 淡入", "Buffer · Routing · Fade"), p)), p))
        .child(div().flex().flex_col().gap(px(6.)).child(exclusive).child(gapless))
        .child(crossfade)
        .child(grid)
        .into_any_element()
}

/// Reads "目标 X · 实际 Y · …" into its two rates and the rest.
fn rates(c: &Ctx, hint: &str) -> Option<(String, String, String)> {
    let mut parts = hint.split(" · ");
    let (t, a) = if c.en() { ("Target ", "Actual ") } else { ("目标 ", "实际 ") };
    let target = parts.next()?.strip_prefix(t)?;
    let actual = parts.next()?.strip_prefix(a)?;
    let target = if target == "Device" { c.t("跟随设备", "Device").to_owned() } else { target.to_owned() };
    Some((target, actual.to_owned(), parts.collect::<Vec<_>>().join(" · ")))
}

fn stage(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.output, &c.p);
    let mut body = card(p).child(head(
        3,
        c.t("输出级", "Output stage"),
        Some(meta(c.t("采样率锁 · 重采样 · 抖动", "Rate lock · SRC · Dither"), p)),
        p,
    ));
    if let Some((target, actual, rest)) = rates(c, &d.stage_hint) {
        let k = c.beat.out(0.2, 0.7);
        let figure_pair = |label: &str, value: String, tone: Hsla| {
            let (n, u) = split_unit(&value);
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child(label.to_owned()))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(4.))
                        .child(figure(twilight_ui::nova::title(24.), FontWeight::BOLD).text_color(tone).truncate().child(n))
                        .child(hei(12., FontWeight::SEMIBOLD).text_color(p.mute).child(u)),
                )
        };
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(14.))
                .rounded(twilight_ui::nova::rad(18.))
                .bg(if d.stage_active { p.tint(p.warn) } else { p.field })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(figure_pair(c.t("目标", "Target"), target, p.ink))
                        .child(posed(
                            arrow(if d.stage_active { p.warn } else { p.accent }, 1.8).w(px(22.)).h(px(12.)).flex_shrink_0(),
                            1.,
                            -8. * (1. - k),
                            0.,
                        ))
                        .child(figure_pair(c.t("实际", "Actual"), actual, if d.stage_active { p.warn } else { p.accent })),
                )
                .when(!rest.is_empty(), |el| el.child(note(rest, p.soft))),
        );
    } else if !d.stage_hint.is_empty() {
        body = body.child(note(d.stage_hint.clone(), p.soft));
    }
    body.child(
        div()
            .flex()
            .gap(px(10.))
            .child(select(c, "output-target", c.t("目标采样率", "Target Rate"), Field::Target, &d.target, TARGET, w, cx))
            .child(select(c, "output-quality", c.t("重采样器", "Resampler"), Field::Quality, &d.quality, QUALITY, w, cx)),
    )
    .child(select(c, "output-dither", c.t("抖动", "Dither"), Field::Dither, &d.dither, DITHER, w, cx))
    .when(d.stage_active, |el| {
        el.child(caution(
            c.t(
                "采样率锁 / SRC / dither 启用时 outputPerfect=false（graph.outputStage，非 OutputConfig）。",
                "When sample rate lock / SRC / dither is enabled, outputPerfect=false (graph.outputStage, not OutputConfig).",
            ),
            p,
        ))
    })
    .into_any_element()
}
