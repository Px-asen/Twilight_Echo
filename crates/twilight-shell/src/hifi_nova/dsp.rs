//! 音效: the master switch, the modules it gates, loudness and the stereo image.
use super::Ctx;
use super::kit::*;
use crate::echo::*;
use crate::hifi_dsp::{Action, MODES};
use crate::view_model::ShellAction;
use gpui::{AnyElement, App, Div, FontWeight, Window, canvas, div, prelude::*, px};
use std::{
    f32::consts::{PI, TAU},
    rc::Rc,
};

pub(super) fn page(c: &Ctx, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    vec![master(c, w, cx), modules(c, w, cx), loudness(c, w, cx), stereo(c, w, cx), links(c, w, cx)]
}

/// The classic deck's rule: links always work; everything else needs the rack, and only the
/// master switch works while the rack is off.
fn allowed(c: &Ctx, id: &str) -> bool {
    let d = &c.h.dsp;
    id.starts_with("dsp-link-") || (d.loaded && (d.master || id == "dsp-master"))
}

fn deck(c: &Ctx, a: Action) -> Act {
    c.send(ShellAction::DspDeck(a))
}

/// A bare switch that is its own button.
fn toggle(c: &Ctx, id: &'static str, label: &str, on: bool, a: Action, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &c.p;
    let enabled = allowed(c, id);
    let k = glide(format!("{id}-nova-knob"), if on { 1. } else { 0. }, 0.34, &c.mo, w, cx);
    let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let accent = p.accent;
    let el = press(id, label.to_owned(), enabled, div().p(px(3.)).rounded_full().child(switch(k, enabled, p, p.accent, 26.)), deck(c, a))
        .flex_shrink_0()
        .rounded_full()
        .aria_selected(on)
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over));
    posed(el, 1. + 0.05 * hv, 0., 0.)
}

/// A small soft pill bound to the deck's enable rule.
fn chip(c: &Ctx, id: &'static str, label: &str, act: Act, w: &mut Window, cx: &mut App) -> AnyElement {
    pill(id, label, Pill::Soft, allowed(c, id), act, &c.p, &c.mo, w, cx)
}

#[allow(clippy::too_many_arguments)]
fn deck_slider(
    c: &Ctx,
    id: &'static str,
    label: &str,
    shown: String,
    value: f64,
    range: (f64, f64, f64),
    origin: f64,
    f: fn(f64) -> Action,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let p = &c.p;
    let d = &c.h.dsp;
    let actions = c.actions.clone();
    let rail = slider(id, id, value, range, origin, !d.loaded || !d.master, p, &c.mo, w, cx, move |v, _, _, _| {
        actions.dispatch(&ShellAction::DspDeck(f(v)))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(hei(12.5, FontWeight::MEDIUM).text_color(p.mute).child(label.to_owned()))
                .child(figure(13., FontWeight::BOLD).text_color(p.accent).child(shown)),
        )
        .child(rail)
}

fn pct(x: f64) -> String {
    format!("{}%", x.round() as i32)
}

/// The rack's front: one large switch and a meter that dances while the chain processes.
fn master(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (h, d, p) = (c.h, &c.h.dsp, &c.p);
    let live = d.master && c.play.present && h.signal.engaged;
    let on_k = glide("dsp-master-nova-on", if d.master { 1. } else { 0. }, 0.5, &c.mo, w, cx);
    let live_k = glide("dsp-master-nova-live", if live { 1. } else { 0. }, 0.7, &c.mo, w, cx);
    let phase = drive("dsp-master-nova-phase", 0.9 * live_k.max(0.15 * on_k) * c.amp, &c.mo, w, cx);
    let status = if !d.master {
        c.t("旁路 · 样本直通优先", "Bypass · Bit-exact priority")
    } else if live {
        c.t("处理链正在处理", "Processing active")
    } else if c.play.present && h.signal.dsd_passthrough {
        c.t("DSD 直通 · 已旁路", "DSD passthrough · Bypassed")
    } else {
        c.t("处理链已开启 · 待命", "Chain enabled · Standby")
    };
    let enabled = allowed(c, "dsp-master");
    let (over, hv) = hover("dsp-master-nova-hover", &c.mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let bg = mix(mix(p.lift, p.hover_field(), hv * (1. - on_k)), p.accent, on_k);
    let fg = mix(p.ink, p.on, on_k);
    let (ink, accent, amp) = (fg, p.accent, c.amp);
    let spectrum = c.play.spectrum.clone();
    let bars = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let n = 18usize;
            let gap = 4.;
            let bar = ((bw - gap * (n as f32 - 1.)) / n as f32).max(2.);
            let mut polys: Vec<Pts> = vec![];
            for i in 0..n {
                let u = i as f32 / (n - 1) as f32;
                let wave = 0.5 + 0.5 * (phase * TAU + i as f32 * 0.62).sin() * (phase * TAU * 0.6 + i as f32 * 0.31).cos();
                let spec = if spectrum.is_empty() {
                    0.
                } else {
                    spectrum[((u * spectrum.len() as f32) as usize).min(spectrum.len() - 1)].clamp(0., 1.)
                };
                let energy = (wave * 0.55 + spec * amp * 0.75).min(1.);
                let k = 0.16 + 0.84 * (live_k * energy + (1. - live_k) * on_k * 0.22 * (0.6 + 0.4 * wave));
                let hgt = (bh * k).max(bar);
                let x = o.0 + i as f32 * (bar + gap);
                let r = bar / 2.;
                let (top, bottom) = (o.1 + bh - hgt, o.1 + bh);
                let mut pts = arc_pts(x + r, top + r, r, PI, TAU);
                pts.extend(arc_pts(x + r, bottom - r, r, 0., PI));
                polys.push(pts);
            }
            fill_polys(w, (0., 0.), &polys, ink.opacity(0.22 + 0.5 * on_k.max(0.)));
        },
    )
    .w_full()
    .h(px(46.));
    let k = glide("dsp-master-nova-knob", if d.master { 1. } else { 0. }, 0.34, &c.mo, w, cx);
    let knob_tint = mix(p.accent, p.on.opacity(0.35), on_k);
    let head_row = press(
        "dsp-master",
        c.t("音效总开关", "Master DSP"),
        enabled,
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(18.))
            .rounded(twilight_ui::nova::rad(26.))
            .bg(bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(hei(19., FontWeight::BOLD).text_color(fg).child(c.t("音效处理", "Sound processing")))
                            .child(hei(12.5, FontWeight::MEDIUM).text_color(fg.opacity(0.7)).child(status)),
                    )
                    .child(switch(k, enabled, p, knob_tint, 30.)),
            )
            .child(bars),
        deck(c, Action::Master(!d.master)),
    )
    .aria_selected(d.master)
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over));
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(posed(head_row, 1. + 0.012 * hv, 0., 0.))
        .when(!d.error.is_empty(), |el| el.child(caution(d.error.clone(), p)))
        .into_any_element()
}

/// One module: a key disc, its name and state, a switch, and whatever it needs below.
fn module(c: &Ctx, kind: usize, title: &str, sub: String, on: bool, switch_el: AnyElement, extra: Option<AnyElement>, w: &mut Window, cx: &mut App) -> Div {
    let p = &c.p;
    let k = glide(format!("hifi-nova-module-{kind}"), if on { 1. } else { 0. }, 0.4, &c.mo, w, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(14.))
        .rounded(twilight_ui::nova::rad(20.))
        .bg(mix(p.field, p.paper, k))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(38.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(p.lift, p.accent, k))
                        .child(mark(kind, mix(p.accent, p.on, k), 12.)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(hei(14.5, FontWeight::BOLD).text_color(p.ink).truncate().child(title.to_owned()))
                        .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(sub)),
                )
                .child(switch_el),
        )
        .children(extra)
}

fn modules(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.dsp, &c.p);
    let signal = &c.h.signal;
    let measured = c.play.present && signal.present && !c.h.output_released && !d.pending;
    let eq_sub = if !d.master || !d.eq {
        c.t("旁路", "Bypass").to_owned()
    } else if measured && signal.dsd_passthrough {
        c.t("DSD 直通 · 已旁路", "DSD passthrough · Bypassed").to_owned()
    } else if measured && !signal.eq_active {
        c.t("已开启 · 未处理", "Enabled · Inactive").to_owned()
    } else {
        let mode = if d.eq_mode == "parametric" { c.t("参数", "Parametric") } else { c.t("图形", "Graphic") };
        format!("{mode} · {} {:.1} dB", c.t("前级", "Preamp"), d.eq_preamp)
    };
    let eq_switch = toggle(c, "dsp-eq", c.t("均衡器", "Equalizer"), d.master && d.eq, Action::Equalizer(!d.eq), w, cx);
    let eq_open = chip(c, "dsp-eq-page", c.t("打开均衡器", "Open EQ"), c.send(ShellAction::OpenEqualizer), w, cx);
    let eq = module(
        c,
        0,
        c.t("均衡器", "Equalizer"),
        eq_sub,
        d.master && d.eq && measured && signal.eq_active,
        eq_switch,
        Some(div().flex().child(eq_open).into_any_element()),
        w,
        cx,
    );

    let cf_switch = toggle(c, "dsp-crossfeed", c.t("耳机串音", "Crossfeed"), d.master && d.crossfeed, Action::Crossfeed(!d.crossfeed), w, cx);
    let strength = deck_slider(
        c,
        "dsp-strength",
        c.t("强度", "Strength"),
        pct(100. * d.strength),
        d.strength * 100.,
        (0., 100., 1.),
        0.,
        |v| Action::Strength(v / 100.),
        w,
        cx,
    );
    let cf = module(
        c,
        1,
        c.t("耳机串音", "Crossfeed"),
        format!("{} · {}", c.t("让耳机听感接近音箱", "Speaker-like headphones"), pct(100. * d.strength)),
        d.master && d.crossfeed,
        cf_switch,
        Some(strength.into_any_element()),
        w,
        cx,
    );

    let ir_name = if d.ir.is_empty() {
        c.t("未载入 IR", "No IR loaded").to_owned()
    } else {
        d.ir.rsplit(['/', '\\']).next().unwrap_or(&d.ir).to_owned()
    };
    let cv_switch = toggle(c, "dsp-convolver", c.t("卷积混响", "Convolver"), d.master && d.convolver, Action::Convolver(!d.convolver), w, cx);
    let choose = chip(
        c,
        "dsp-ir-choose",
        if d.ir.is_empty() { c.t("载入 IR", "Load IR") } else { c.t("更换 IR", "Change IR") },
        deck(c, Action::ChooseIr),
        w,
        cx,
    );
    let clear = (!d.ir.is_empty()).then(|| chip(c, "dsp-ir-clear", c.t("清除", "Clear"), deck(c, Action::SetIr(String::new())), w, cx));
    let cv = module(
        c,
        2,
        c.t("卷积", "Convolver"),
        ir_name,
        d.master && d.convolver,
        cv_switch,
        Some(div().flex().gap(px(8.)).child(choose).children(clear).into_any_element()),
        w,
        cx,
    );

    card(p)
        .child(head(1, c.t("处理模块", "Modules"), Some(meta(c.t("由总开关统一控制", "Gated by master"), p)), p))
        .child(div().flex().flex_col().gap(px(8.)).when(!d.master, |el| el.opacity(0.5)).child(eq).child(cf).child(cv))
        .into_any_element()
}

fn mode_label(en: bool, key: &str) -> &'static str {
    match (key, en) {
        ("off", false) => "关闭",
        ("track", false) => "单曲 · R128",
        ("album", false) => "专辑 · R128",
        ("loudnorm", false) => "响度标准化（EBU R128）",
        ("off", true) => "Off",
        ("track", true) => "Track / R128",
        ("album", true) => "Album / R128",
        _ => "Loudnorm (EBU R128)",
    }
}

fn loudness(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.dsp, &c.p);
    let enabled = d.loaded && d.master;
    let slot = w.use_keyed_state("hifi-dsp-menu", cx, |_, _| false);
    let open = *slot.read(cx);
    let mode = MODES.iter().find(|(m, _, _)| *m == d.mode).map_or("off", |m| m.1);
    let toggle_slot = slot.clone();
    let toggle: Toggle = Rc::new(move |b, w, cx| {
        toggle_slot.update(cx, |s, _| *s = b);
        w.refresh();
    });
    let actions = c.actions.clone();
    let choose: Choose = Rc::new(move |s, w, cx| {
        slot.update(cx, |v, _| *v = false);
        w.refresh();
        if let Some((mode, _, _)) = MODES.iter().find(|(_, k, _)| *k == s) {
            actions.dispatch(&ShellAction::DspDeck(Action::Mode(*mode)))
        }
    });
    let normalization = pick(
        PickSpec {
            id: "dsp-normalization",
            label: c.t("音量标准化", "ReplayGain"),
            value: mode,
            options: MODES.iter().map(|(_, k, _)| ((*k).to_owned(), mode_label(c.en(), k).to_owned())).collect(),
            disabled: !enabled,
            open,
        },
        toggle,
        choose,
        p,
        &c.mo,
        w,
        cx,
    );
    let clip = switch_row(
        "dsp-clip",
        c.t("削波保护", "Clip Guard"),
        if d.clip { c.t("已开启", "Enabled") } else { c.t("已关闭", "Off") },
        d.clip,
        allowed(c, "dsp-clip"),
        deck(c, Action::Clip(!d.clip)),
        p,
        &c.mo,
        w,
        cx,
    );
    let preamp = deck_slider(
        c,
        "dsp-preamp",
        c.t("增益前级", "RG Preamp"),
        format!("{:+.1} dB", d.preamp),
        d.preamp,
        (-12., 12., 0.1),
        0.,
        Action::Preamp,
        w,
        cx,
    );
    card(p)
        .child(head(2, c.t("响度", "Loudness"), Some(meta(c.t("回放增益 · 削波", "ReplayGain · Clip"), p)), p))
        .child(normalization)
        .when(!d.loudnorm.is_empty(), |el| el.child(note(d.loudnorm.clone(), p.mute)))
        .child(preamp)
        .child(clip)
        .into_any_element()
}

/// Where the two channels sit, drawn as two discs on a stage; width spreads them, balance
/// slides them, an inverted channel turns hollow.
fn image(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.dsp, &c.p);
    let bal = glide("dsp-stage-nova-bal", d.balance as f32, 0.4, &c.mo, w, cx);
    let wid = glide("dsp-stage-nova-wid", d.width as f32, 0.4, &c.mo, w, cx);
    let left = glide("dsp-stage-nova-left", if d.left { 1. } else { 0. }, 0.3, &c.mo, w, cx);
    let right = glide("dsp-stage-nova-right", if d.right { 1. } else { 0. }, 0.3, &c.mo, w, cx);
    let pulse = drive("dsp-stage-nova-pulse", 0.55 * c.amp, &c.mo, w, cx);
    let open = c.beat.out(0.15, 0.8);
    let (accent, mute, hair, page, amp) = (p.accent, p.mute, p.hair, p.field, c.amp);
    let mono = d.mono;
    let stage = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let cy = bh * 0.5;
            let centre = bw * 0.5 + bal * bw * 0.3;
            let spread = if mono { 0. } else { (wid / 2.).clamp(0., 1.) * bw * 0.3 * open };
            let (lx, rx) = (centre - spread, centre + spread);
            // Floor line and the centre tick.
            stroke_line(w, o, &vec![(14., cy), (bw - 14., cy)], false, 1.5, hair);
            stroke_line(w, o, &vec![(bw / 2., cy - 8.), (bw / 2., cy + 8.)], false, 1.5, mute.opacity(0.5));
            // The image: a soft band between the channels.
            let band = 22.;
            let mut pts = arc_pts(lx, cy, band / 2., PI / 2., PI * 1.5);
            pts.extend(arc_pts(rx, cy, band / 2., -PI / 2., PI / 2.));
            fill_polys(w, o, &[pts], accent.opacity(0.16));
            // Ripples out of each channel while music plays.
            for (x, sign) in [(lx, -1.), (rx, 1.)] {
                for n in 0..3 {
                    let t = (pulse + n as f32 / 3.).fract();
                    let r = 16. + t * 26.;
                    let a = (1. - t).powi(2) * 0.45 * amp;
                    if a > 0.01 {
                        let (a0, a1) = if sign < 0. { (PI * 0.7, PI * 1.3) } else { (-PI * 0.3, PI * 0.3) };
                        let arc = arc_pts(x, cy, r, a0, a1);
                        stroke_line(w, o, &arc, false, 2., accent.opacity(a));
                    }
                }
            }
            for (x, inv) in [(lx, left), (rx, right)] {
                dot(w, o, (x, cy), 15., accent);
                if inv > 0.01 {
                    dot(w, o, (x, cy), 15. - 3.5 - (1. - inv) * 11.5, page);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();
    // Channel letters ride on top of the discs.
    let inner = c.inner;
    let centre = inner * 0.5 + bal * inner * 0.3;
    let spread = if mono { 0. } else { (wid / 2.).clamp(0., 1.) * inner * 0.3 * open };
    let letter = |x: f32, text: &'static str, inv: f32| {
        div()
            .absolute()
            .top(px(48. - 15.))
            .left(px(x - 15.))
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .child(hei(12., FontWeight::BOLD).text_color(mix(p.on, p.accent, inv)).child(text))
    };
    let (l, r) = if c.en() { ("L", "R") } else { ("左", "右") };
    div()
        .relative()
        .w_full()
        .h(px(96.))
        .rounded(twilight_ui::nova::rad(18.))
        .bg(p.field)
        .child(stage)
        .child(letter(centre - spread, l, left))
        .child(letter(centre + spread, r, right))
        .into_any_element()
}

fn phase_tile(c: &Ctx, id: &'static str, title: &str, on: bool, a: Action, flip_seed: f32, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &c.p;
    let enabled = allowed(c, id);
    let k = glide(format!("{id}-nova-on"), if on { 1. } else { 0. }, 0.36, &c.mo, w, cx);
    let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let accent = p.accent;
    let fg = mix(p.ink, p.on, k);
    let el = press(
        id,
        title.to_owned(),
        enabled,
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(10.))
            .rounded(twilight_ui::nova::rad(18.))
            .bg(mix(mix(p.field, p.hover_field(), hv), p.accent, k))
            .child(wave_mark(mix(p.accent, p.on, k), 26., 16., (k * 2. - 1.) * flip_seed.signum()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(hei(13., FontWeight::SEMIBOLD).text_color(fg).truncate().child(title.to_owned()))
                    .child(
                        hei(11.5, FontWeight::MEDIUM)
                            .text_color(fg.opacity(0.66))
                            .child(if on { c.t("已反相", "Inverted") } else { c.t("正常", "Normal") }),
                    ),
            ),
        deck(c, a),
    )
    .flex_1()
    .min_w_0()
    .aria_selected(on)
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |el| el.opacity(0.5));
    posed(el, 1. + 0.02 * hv, 0., 0.)
}

fn stereo(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let (d, p) = (&c.h.dsp, &c.p);
    let en = c.en();
    let side = |x: f64| {
        let i = x.round() as i32;
        if i == 0 {
            if en { "C".to_owned() } else { "居中".to_owned() }
        } else if en {
            format!("{}{}", if i > 0 { "R" } else { "L" }, i.abs())
        } else {
            format!("{} {}", if i > 0 { "右" } else { "左" }, i.abs())
        }
    };
    let active = d.stereo_active();
    let reset = active.then(|| chip(c, "dsp-reset", c.t("复位", "Reset"), deck(c, Action::Reset), w, cx));
    let stage = image(c, w, cx);
    let balance = deck_slider(
        c,
        "dsp-balance",
        c.t("平衡", "Balance"),
        side(100. * d.balance),
        d.balance * 100.,
        (-100., 100., 1.),
        0.,
        |v| Action::Balance(v / 100.),
        w,
        cx,
    );
    let width = deck_slider(
        c,
        "dsp-width",
        c.t("宽度", "Width"),
        pct(100. * d.width),
        d.width * 100.,
        (0., 200., 1.),
        100.,
        |v| Action::Width(v / 100.),
        w,
        cx,
    );
    let left = phase_tile(c, "dsp-left", c.t("左声道相位", "L Phase"), d.left, Action::InvertLeft(!d.left), -1., w, cx);
    let right = phase_tile(c, "dsp-right", c.t("右声道相位", "R Phase"), d.right, Action::InvertRight(!d.right), 1., w, cx);
    let mut parts = vec![
        format!("{} {}", c.t("平衡", "Balance"), if d.balance == 0. { "0".into() } else { side(100. * d.balance) }),
        format!("{} {}", c.t("宽度", "Width"), pct(100. * d.width)),
    ];
    for (on, s) in [
        (d.left, c.t("左声道反相", "L Invert")),
        (d.right, c.t("右声道反相", "R Invert")),
        (d.swap, c.t("左右交换", "L/R Swap")),
        (d.mono, c.t("单声道", "Mono")),
    ] {
        if on {
            parts.push(s.to_owned());
        }
    }
    let summary = if active {
        if en {
            format!("{} (disables bit-perfect)", parts.join(" · "))
        } else {
            format!("{}（会关闭比特完美）", parts.join(" · "))
        }
    } else {
        c.t("平衡 0 · 宽度 100% · 相位正常", "Balance 0 · Width 100% · Normal phase").to_owned()
    };
    card(p)
        .child(head(3, c.t("声场", "Stereo"), reset, p))
        .child(stage)
        .child(note(summary, if active { p.soft } else { p.mute }))
        .child(div().flex().flex_col().gap(px(12.)).when(!d.master, |el| el.opacity(0.5)).child(balance).child(width))
        .child(div().flex().gap(px(8.)).child(left).child(right))
        .when(active, |el| {
            el.child(caution(
                c.t(
                    "平衡 / 宽度 / 相位写入 graph stereoField + channelStrip，会关闭 outputPerfect。",
                    "Balance / Width / Phase write to graph stereoField + channelStrip and disable outputPerfect.",
                ),
                p,
            ))
        })
        .into_any_element()
}

fn links(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &c.p;
    let rows = [
        ("dsp-link-eq", 0, c.t("进入均衡器页面", "Open EQ Page"), c.t("图形 / 参数均衡", "Graphic / Parametric EQ"), ShellAction::OpenEqualizer),
        ("dsp-link-full", 2, c.t("完整音效设置", "Full DSP Settings"), c.t("高级参数", "Advanced Parameters"), ShellAction::OpenDspSettings),
    ];
    let mut list = div().flex().flex_col().gap(px(2.)).mx(px(-8.)).my(px(-6.));
    for (id, kind, title, sub, action) in rows {
        list = list.child(link(id, kind, title, sub, allowed(c, id), c.send(action), p, &c.mo, w, cx));
    }
    card(p).child(list).into_any_element()
}
