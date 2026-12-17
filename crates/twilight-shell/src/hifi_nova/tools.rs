//! 工具: the sleep dial, the playback-rate rail, the A-B loop strip, casting and bookmarks.
//! Every classic control id, audit rect and transport handshake is kept.
use super::Ctx;
use super::kit::*;
use crate::echo::*;
use crate::hifi_tools::{choices, describe, format_tool_time};
use crate::player_bar::{CastDeckAction, CastDeckBridge, HifiToolsAction, HifiToolsBridge};
use crate::view_model::ShellAction;
use gpui::{AnyElement, App, Div, FontWeight, MouseButton, Role, SharedString, Window, canvas, div, prelude::*, px};
use std::{
    f32::consts::{PI, TAU},
    rc::Rc,
    sync::Arc,
};
use twilight_core::playback::{AbLoopMode, BookmarkKind};
use twilight_core::{SleepTimerMode as Mode, SleepTimerState};
use twilight_ui::BohrInput;

type ToolCb = Option<Arc<dyn Fn(HifiToolsAction, &mut App) + Send + Sync>>;
type CastCb = Option<Arc<dyn Fn(CastDeckAction, &mut App) + Send + Sync>>;

fn tool(cb: &ToolCb, a: HifiToolsAction) -> Act {
    let cb = cb.clone();
    Rc::new(move |_, cx| {
        if let Some(f) = &cb {
            f(a.clone(), cx)
        }
    })
}

fn cast(cb: &CastCb, a: CastDeckAction) -> Act {
    let cb = cb.clone();
    Rc::new(move |_, cx| {
        if let Some(f) = &cb {
            f(a.clone(), cx)
        }
    })
}

pub(super) fn page(c: &Ctx, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let tools = cx.try_global::<HifiToolsBridge>().cloned().unwrap_or_default();
    let deck = cx.try_global::<CastDeckBridge>().cloned().unwrap_or_default();
    vec![
        sleep(c, w, cx),
        rate(c, w, cx),
        ab_loop(c, &tools, w, cx),
        casting(c, &deck, w, cx),
        bookmarks(c, &tools, w, cx),
    ]
}

/// A flat bar with round ends from `x0` to `x1`, centred on `y`.
fn bar(w: &mut Window, o: (f32, f32), x0: f32, x1: f32, y: f32, t: f32, color: gpui::Hsla) {
    let r = t / 2.;
    let (l, h) = (x0.min(x1), x0.max(x1));
    let (a, b) = (l + r, (h - r).max(l + r));
    // One stadium polygon, so translucent inks do not double up where caps would overlap.
    let mut pts = arc_pts(b, y, r, -PI / 2., PI / 2.);
    pts.extend(arc_pts(a, y, r, PI / 2., PI * 1.5));
    fill_polys(w, o, &[pts], color);
}

/// Replays a short settle whenever `sig` changes.
fn swap(key: &'static str, sig: u64, c: &Ctx, w: &mut Window, cx: &mut App) -> f32 {
    let t = run(key, sig, w, cx);
    c.mo.beat(Some(t)).out(0., 0.42)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

// ---------------------------------------------------------------------------------------------
// 睡眠定时
// ---------------------------------------------------------------------------------------------

enum Face {
    Off,
    Count { left: i64, total: i64 },
    Track,
    Queue,
    Fired,
}

/// The sleep dial: a ring that empties as the timer runs, and a crescent that breathes in the
/// middle while it is armed. Queue-end timers have no deadline, so three arcs orbit instead.
fn dial(side: f32, frac: f32, spin: Option<f32>, bob: f32, on: f32, p: &Pal) -> impl IntoElement {
    let (track, accent, moon, bg) = (p.track(), p.accent, mix(p.mute, p.accent, on), p.lift);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let c = side / 2.;
            let (r, t) = (c - 5., 6.);
            stroke_line(w, o, &circle_pts(c, c, r, 96), true, t, track);
            if let Some(a) = spin {
                for n in 0..3 {
                    let a0 = a + n as f32 * TAU / 3.;
                    let a1 = a0 + 0.95 * on;
                    stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, t, accent);
                    dot(w, o, (c + r * a0.cos(), c + r * a0.sin()), t / 2., accent);
                    dot(w, o, (c + r * a1.cos(), c + r * a1.sin()), t / 2., accent);
                }
            } else if frac > 0.002 {
                let a0 = -PI / 2.;
                let a1 = a0 + TAU * frac.min(0.9995);
                stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, t, accent);
                dot(w, o, (c + r * a0.cos(), c + r * a0.sin()), t / 2., accent);
                dot(w, o, (c + r * a1.cos(), c + r * a1.sin()), t / 2., accent);
            }
            let mr = side * 0.17;
            let (mx, my) = (c - mr * 0.12, c + bob);
            dot(w, o, (mx, my), mr, moon);
            let bite = 0.35 + 0.55 * on;
            dot(w, o, (mx + mr * 0.55 * bite + mr * 0.1, my - mr * 0.42 * bite), mr * 0.84, bg);
            if on > 0.01 {
                for (i, (sx, sy, sr)) in [(0.3_f32, -0.34_f32, 1.6_f32), (0.42, -0.08, 1.1)].into_iter().enumerate() {
                    let twinkle = 0.5 + 0.5 * (bob * 1.7 + i as f32 * 2.).sin();
                    dot(w, o, (c + side * sx * 0.62, c + side * sy * 0.62), sr, accent.opacity(on * (0.4 + 0.6 * twinkle)));
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

fn sleep(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = c.p;
    let timer = c.h.sleep_timer.clone();
    let default = c.h.sleep_default_minutes;
    let (value, explain) = describe(c.locale, timer.as_ref(), default);
    let options = choices(c.locale, default, timer.as_ref().filter(|s| s.active).and_then(|s| s.minutes));
    let menu = w.use_keyed_state("hifi-sleep-choices", cx, |_, _| None::<Option<SleepTimerState>>);
    let open = menu.read(cx).is_some();

    let face = match &timer {
        None => Face::Off,
        Some(t) if t.triggered => Face::Fired,
        Some(t) => match t.mode {
            Mode::Minutes => {
                let now = now_ms();
                let total = t.minutes.unwrap_or(default).max(1) as i64 * 60_000;
                Face::Count { left: (t.ends_at_ms.unwrap_or(now) - now).max(0), total }
            }
            Mode::TrackEnd => Face::Track,
            Mode::QueueEnd => Face::Queue,
        },
    };
    let frac = match face {
        Face::Off | Face::Fired | Face::Queue => 0.,
        Face::Count { left, total } => (left as f32 / total as f32).clamp(0., 1.),
        Face::Track if c.play.duration > 0. => (1. - c.play.position / c.play.duration).clamp(0., 1.) as f32,
        Face::Track => 1.,
    };
    let on = !matches!(face, Face::Off);
    let k_on = glide("hifi-sleep-nova-on", if on { 1. } else { 0. }, 0.55, &c.mo, w, cx);
    let shown = glide("hifi-sleep-nova-frac", frac, 0.8, &c.mo, w, cx);
    let spin = matches!(face, Face::Queue).then(|| drive("hifi-sleep-nova-spin", 0.7 * c.amp, &c.mo, w, cx));
    let bob = drive("hifi-sleep-nova-bob", 1.3 * c.amp * k_on, &c.mo, w, cx).sin() * 1.6;

    let fade = timer.as_ref().map_or(0, |t| t.fade_seconds);
    let (big, unit, sub): (String, &str, String) = match face {
        Face::Off => (c.t("未开启", "Off").into(), "", explain.clone()),
        Face::Count { left, total } => {
            let minutes = ((left + 59_999) / 60_000).max(1);
            let total = total / 60_000;
            let mut sub = if c.en() {
                format!("{total} min timer, then playback stops")
            } else {
                format!("{total} 分钟定时，到点后停止播放")
            };
            if fade > 0 {
                sub.push_str(&if c.en() { format!(" · {fade}s fade") } else { format!("，末尾 {fade} 秒淡出") });
            }
            (minutes.to_string(), c.t("分钟", "min"), sub)
        }
        Face::Track => (c.t("本曲结束时", "At track end").into(), "", explain.clone()),
        Face::Queue => (c.t("队列播完时", "At queue end").into(), "", explain.clone()),
        Face::Fired => (c.t("已触发", "Triggered").into(), "", c.t("正在收尾，随后停止播放", "Winding down, then stopping").into()),
    };
    let numeric = !unit.is_empty();
    let k_big = swap("hifi-sleep-nova-swap", signature(&big), c, w, cx);
    let headline = if numeric {
        div()
            .flex()
            .items_end()
            .gap(px(5.))
            .child(figure(twilight_ui::nova::title(40.), FontWeight::BOLD).text_color(p.ink).child(big))
            .child(hei(14., FontWeight::SEMIBOLD).text_color(p.mute).pb(px(4.)).child(unit.to_owned()))
    } else {
        div().child(hei(21., FontWeight::BOLD).text_color(if on { p.ink } else { p.soft }).child(big))
    };

    let toggle: Toggle = {
        let (menu, snapshot) = (menu.clone(), timer.clone());
        Rc::new(move |open, w, cx| {
            menu.update(cx, |slot, _| *slot = open.then(|| snapshot.clone()));
            w.refresh();
        })
    };
    let choose: Choose = {
        let (menu, fallback, actions, table) = (menu.clone(), timer.clone(), c.actions.clone(), options.clone());
        Rc::new(move |key, w, cx| {
            let Some((_, _, selection)) = table.iter().find(|(k, _, _)| k == key) else {
                return;
            };
            // The snapshot taken when the menu opened is the transport state the user chose
            // against; keyboard steps on a closed menu answer the live timer instead.
            let expected = menu.read(cx).clone().unwrap_or_else(|| fallback.clone());
            actions.dispatch(&ShellAction::SleepTimer { expected, selection: *selection });
            menu.update(cx, |slot, _| *slot = None);
            w.refresh();
        })
    };
    let field = pick(
        PickSpec {
            id: "hifi-sleep",
            label: c.t("停止方式", "Stop when"),
            value: &value,
            options: options.iter().map(|(k, l, _)| (k.clone(), l.clone())).collect(),
            disabled: !c.h.tools_enabled,
            open,
        },
        toggle,
        choose,
        &p,
        &c.mo,
        w,
        cx,
    );

    card(&p)
        .child(head(
            3,
            c.t("睡眠定时", "Sleep timer"),
            on.then(|| badge(c.t("已开启", "Armed"), p.accent, &p).into_any_element()),
            &p,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(dial(76., shown, spin, bob, k_on, &p))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .flex_1()
                        .min_w_0()
                        .child(rise(headline, k_big, 8.))
                        .child(note(sub, p.mute)),
                ),
        )
        .child(div().id("hifi-sleep-combo").w_full().flex().child(field))
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// 播放倍速
// ---------------------------------------------------------------------------------------------

const RATES: [f64; 5] = [0.75, 1., 1.25, 1.5, 2.];

fn rate(c: &Ctx, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = c.p;
    let rate = c.h.playback_rate;
    let num = if rate.fract() == 0. { format!("{rate:.1}") } else { format!("{rate}") };
    let at = RATES
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - rate).abs().total_cmp(&(b.1 - rate).abs()))
        .map_or(1, |(i, _)| i);
    let pos = glide("hifi-rate-nova-pos", at as f32, 0.5, &c.mo, w, cx);
    let enabled = c.h.tools_enabled;
    let (over, hv) = hover("hifi-rate-cycle-nova-hover", &c.mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let native = (rate - 1.).abs() < 1e-6;

    let seg = ((c.inner - 8.) / RATES.len() as f32).max(1.);
    let stretch = (pos.fract() * PI).sin() * seg * 0.32;
    let puck = div()
        .absolute()
        .top(px(4.))
        .bottom(px(4.))
        .left(px(4. + pos * seg - stretch / 2.))
        .w(px(seg + stretch))
        .rounded_full()
        .bg(if native { p.accent } else { mix(p.accent, p.warn, 0.18) });
    let labels = div().absolute().inset_0().flex().children(RATES.iter().enumerate().map(|(i, r)| {
        let k = (1. - (pos - i as f32).abs()).clamp(0., 1.);
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(figure(13.5, FontWeight::SEMIBOLD).text_color(mix(p.soft, p.on, k)).child(format!("{r}×")))
    }));
    let accent = p.accent;
    let rail = press(
        "hifi-rate-cycle",
        c.t("切换播放倍速", "Cycle playback rate"),
        enabled,
        div()
            .relative()
            .w_full()
            .h(px(48.))
            .rounded_full()
            .bg(mix(p.field, p.hover_field(), hv))
            .child(puck)
            .child(labels),
        c.send(ShellAction::CyclePlaybackRate),
    )
    .w_full()
    .rounded_full()
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .when(!enabled, |d| d.opacity(0.45));

    let k_num = swap("hifi-rate-nova-swap", signature(&num), c, w, cx);
    let figure_row = div()
        .flex()
        .items_end()
        .gap(px(3.))
        .child(figure(twilight_ui::nova::title(40.), FontWeight::BOLD).text_color(p.ink).child(num))
        .child(figure(twilight_ui::nova::title(24.), FontWeight::BOLD).text_color(p.accent).pb(px(3.)).child("×"));

    card(&p)
        .child(head(1, c.t("播放倍速", "Playback rate"), Some(meta(c.t("点按色带切换", "Tap the rail"), &p)), &p))
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap(px(12.))
                .child(rise(figure_row, k_num, 8.))
                .child(div().pb(px(5.)).child(if native {
                    badge(c.t("原速 · 保持 bit-perfect", "Native · bit-perfect"), p.good, &p)
                } else {
                    badge(c.t("变速中", "Varispeed"), p.warn, &p)
                })),
        )
        .child(posed(rail, 1. + 0.012 * hv, 0., 0.))
        .child(note(
            c.t(
                "循环切换 0.75× → 1× → 1.25× → 1.5× → 2×。非 1× 会关闭 bit-perfect。",
                "Cycles 0.75× → 1× → 1.25× → 1.5× → 2×. Any rate but 1× disables bit-perfect.",
            ),
            p.mute,
        ))
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// 区间循环
// ---------------------------------------------------------------------------------------------

fn ab_loop(c: &Ctx, b: &HifiToolsBridge, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = c.p;
    let ab = &b.ab_loop;
    let ab_enabled = c.h.tools_enabled && ab.available;
    let active = matches!(ab.mode, AbLoopMode::Native | AbLoopMode::Soft);
    let live = c.h.tools_enabled && !ab.available;
    let has = ab.a.is_some() || ab.b.is_some();
    let (status, tone) = if active {
        (c.t("循环中", "Looping"), p.accent)
    } else if ab.a.is_some() {
        (c.t("已设起点 A", "Point A set"), p.accent)
    } else if live {
        (c.t("不可用", "Unavailable"), p.warn)
    } else {
        (c.t("未设置", "Not set"), p.mute)
    };
    let hint = if live {
        c.t("直播流不支持 A-B 循环", "Live streams do not support A-B loops")
    } else if ab.a.is_none() {
        c.t("设置 A-B 循环起点", "Set A-B loop start")
    } else if ab.b.is_none() {
        c.t("设置 A-B 循环终点（右键清除）", "Set A-B loop end (right-click to clear)")
    } else {
        c.t("清除 A-B 循环（右键也可清除）", "Clear A-B loop (right-click also clears)")
    };

    let (dur, pos) = if b.duration_sec > 0. {
        (b.duration_sec, b.position_sec)
    } else {
        (c.play.duration, c.play.position)
    };
    let ratio = move |s: f64| if dur > 0. { (s / dur).clamp(0., 1.) as f32 } else { 0. };
    let ka = glide("hifi-ab-nova-a", if ab.a.is_some() { 1. } else { 0. }, 0.42, &c.mo, w, cx);
    let kb = glide("hifi-ab-nova-b", if ab.b.is_some() { 1. } else { 0. }, 0.42, &c.mo, w, cx);
    let kl = glide("hifi-ab-nova-loop", if active { 1. } else { 0. }, 0.5, &c.mo, w, cx);
    let shine = drive("hifi-ab-nova-shine", 0.42 * kl * c.amp, &c.mo, w, cx);
    let (ra, rb, rp) = (ab.a.map(ratio), ab.b.map(ratio), ratio(pos));
    let width = c.inner;

    let (track, accent, ink, lift) = (p.track(), p.accent, p.ink, p.lift);
    let glow = mix(p.accent, gpui::white(), if p.dark { 0.45 } else { 0.55 });
    let has_time = dur > 0.;
    let strip = canvas(
        |_, _, _| (),
        move |bd, _, w, _| {
            let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
            let wd = bd.size.width.as_f32();
            let (y, t) = (30., 6.);
            bar(w, o, 0., wd, y, t, track);
            if let Some(a) = ra {
                let xa = a * wd;
                let xb = rb.map_or(rp * wd, |b| b * wd).max(xa);
                let solid = rb.is_some();
                bar(w, o, xa, xa + (xb - xa) * if solid { kb.max(0.35) } else { 1. }, y, t, if solid { accent } else { accent.opacity(0.38) });
                if solid && kl > 0.01 && xb - xa > 12. {
                    let s = xa + (xb - xa) * shine.fract();
                    let (l, r) = ((s - 14.).max(xa + 3.), (s + 14.).min(xb - 3.));
                    if r > l {
                        bar(w, o, l, r, y, t - 2., glow.opacity(kl));
                    }
                }
            }
            for (x, k) in [(ra, ka), (rb, kb)] {
                if let Some(x) = x {
                    let x = x * wd;
                    stroke_line(w, o, &[(x, y - 14. * k), (x, y)], false, 2., accent);
                    dot(w, o, (x, y - 14. * k), 3.2 * k, accent);
                }
            }
            if has_time {
                let x = rp * wd;
                dot(w, o, (x, y), 7.5, lift);
                dot(w, o, (x, y), 4.5, ink);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();
    let letter = |l: &'static str, r: Option<f32>, k: f32| {
        r.map(|r| {
            div()
                .absolute()
                .top_0()
                .left(px((r * width - 4.).clamp(0., (width - 9.).max(0.))))
                .opacity(k)
                .child(figure(11., FontWeight::BOLD).text_color(accent).child(l))
        })
    };
    let lane = div()
        .relative()
        .w_full()
        .h(px(40.))
        .child(strip)
        .children(letter("A", ra, ka))
        .children(letter("B", rb, kb))
        .when(!ab_enabled, |d| d.opacity(0.5));

    let stamp = |l: &'static str, v: Option<f64>| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .size(px(20.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if v.is_some() { p.accent } else { p.field })
                    .child(figure(10.5, FontWeight::BOLD).text_color(if v.is_some() { p.on } else { p.mute }).child(l)),
            )
            .child(
                figure(15., FontWeight::SEMIBOLD)
                    .text_color(if v.is_some() { p.ink } else { p.mute })
                    .child(v.map_or_else(|| "—:—".to_owned(), format_tool_time)),
            )
    };
    let span = match (ab.a, ab.b) {
        (Some(a), Some(b)) if b > a => Some(format_tool_time(b - a)),
        _ => None,
    };
    let stamps = div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(stamp("A", ab.a))
        .child(arrow(p.mute, 1.4).w(px(14.)).h(px(9.)).flex_shrink_0())
        .child(stamp("B", ab.b))
        .child(div().flex_1())
        .children(span.map(|s| {
            hei(12.5, FontWeight::MEDIUM)
                .text_color(p.mute)
                .whitespace_nowrap()
                .child(if c.en() { format!("Span {s}") } else { format!("区间 {s}") })
        }));

    let main_label = if live {
        c.t("不可用", "Unavailable")
    } else if ab.a.is_none() {
        c.t("设起点 A", "Set A")
    } else if ab.b.is_none() {
        c.t("设终点 B", "Set B")
    } else {
        c.t("结束循环", "End loop")
    };
    let (toggle, thv) = pill_core(
        "hifi-ab-loop-toggle",
        main_label,
        hint,
        Pill::Solid,
        ab_enabled,
        tool(&b.on_action, HifiToolsAction::ToggleAbLoop),
        &p,
        &c.mo,
        w,
        cx,
    );
    let right_clear = tool(&b.on_action, HifiToolsAction::ClearAbLoop);
    let (hint_bg, hint_fg) = p.hint_colors();
    let toggle = toggle
        .when(ab_enabled && has, move |d| {
            d.on_mouse_down(MouseButton::Right, move |_, w, cx| {
                cx.stop_propagation();
                right_clear(w, cx)
            })
        })
        .tooltip(move |_, cx| cx.new(|_| Hint { text: hint.into(), bg: hint_bg, fg: hint_fg }).into());
    let clear = pill(
        "hifi-ab-loop-clear",
        c.t("清除", "Clear"),
        Pill::Ghost,
        ab_enabled && has,
        tool(&b.on_action, HifiToolsAction::ClearAbLoop),
        &p,
        &c.mo,
        w,
        cx,
    );

    card(&p)
        .child(head(2, c.t("区间循环", "A-B loop"), Some(badge(status, tone, &p).into_any_element()), &p))
        .child(lane)
        .child(stamps)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(toggle, 1. + 0.04 * thv, 0., 0.))
                .child(clear),
        )
        .child(note(
            c.t(
                "第一次点击设起点，第二次设终点并进入循环；可随时清除。直播流不支持。",
                "First click sets start A, second sets end B and starts looping; clear anytime. Not supported for live streams.",
            ),
            p.mute,
        ))
        .children(ab.error.clone().map(|e| caution(e, &p)))
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// 投送
// ---------------------------------------------------------------------------------------------

fn cast_error(err: &str) -> String {
    let summary = err.trim_start_matches("bridge error: ").trim_start_matches("protocol error: ");
    if let Some(s) = summary.strip_prefix("DLNA SOAP HTTP ")
        && let Some((status, reason)) = s.split_once(": ")
    {
        format!("DLNA SOAP failed ({}): {}", status.split_whitespace().next().unwrap_or(status), reason)
    } else {
        summary.to_owned()
    }
}

fn casting(c: &Ctx, d: &CastDeckBridge, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = c.p;
    let on_air = d.target_name.is_some();
    let ck = glide("hifi-cast-nova-on", if on_air { 1. } else { 0. }, 0.55, &c.mo, w, cx);
    let phase = drive("hifi-cast-nova-pulse", 0.5 * ck * c.amp, &c.mo, w, cx);
    let target = d.target_name.clone().unwrap_or_else(|| c.t("未投送", "Not casting").to_owned());
    let sub = if d.can_cast {
        c.t("当前曲目可投送", "Current track can be cast")
    } else {
        c.t("当前曲目不可投送", "Current track cannot be cast")
    };

    let side = 60.;
    let (accent, field, on, mute) = (p.accent, p.field, p.on, p.mute);
    let emblem = div()
        .relative()
        .size(px(side))
        .flex_shrink_0()
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    let m = side / 2.;
                    for n in 0..2 {
                        let t = (phase + n as f32 * 0.5).fract();
                        let a = (1. - t) * 0.5 * ck;
                        if a > 0.01 {
                            stroke_line(w, o, &circle_pts(m, m, 22. + 7.5 * t, 72), true, 2., accent.opacity(a));
                        }
                    }
                    dot(w, o, (m, m), 22., mix(field, accent, ck));
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(speaker(mix(mute, on, ck), 22., if on_air { 3 } else { 2 }, 0.5 + 0.5 * (phase * TAU).sin())),
        );

    let refresh = pill(
        "hifi-cast-refresh",
        if d.busy { c.t("搜索中…", "Searching…") } else { c.t("刷新", "Refresh") },
        Pill::Ghost,
        !d.busy,
        cast(&d.on_action, CastDeckAction::Refresh),
        &p,
        &c.mo,
        w,
        cx,
    );
    let stop = on_air.then(|| {
        pill(
            "hifi-cast-stop",
            c.t("停止投送", "Stop"),
            Pill::Soft,
            !d.busy,
            cast(&d.on_action, CastDeckAction::Stop),
            &p,
            &c.mo,
            w,
            cx,
        )
    });
    let k_target = swap("hifi-cast-nova-swap", signature(&target), c, w, cx);

    let mut body = card(&p)
        .id("hifi-cast-dlna-card")
        .child(head(0, c.t("投送", "Cast"), Some(refresh), &p))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(emblem)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(rise(
                            hei(17., FontWeight::BOLD).text_color(if on_air { p.ink } else { p.soft }).truncate().child(target),
                            k_target,
                            6.,
                        ))
                        .child(hei(12.5, FontWeight::NORMAL).text_color(p.mute).truncate().child(sub)),
                )
                .children(stop),
        );

    if d.busy {
        let spin = drive("hifi-cast-nova-search", 0.6, &c.mo, w, cx);
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(12.))
                .rounded(twilight_ui::nova::rad(18.))
                .bg(p.field)
                .child(hollow(p.accent, 16., spin * TAU, 2.))
                .child(note(c.t("正在搜索设备…", "Searching for devices…"), p.mute)),
        );
    } else if d.devices.is_empty() {
        body = body.child(
            div().px(px(14.)).py(px(12.)).rounded(twilight_ui::nova::rad(18.)).bg(p.field).child(note(
                c.t(
                    "未发现投送设备（DLNA / Chromecast）。请确认设备在线且本机已开启远程控制服务。",
                    "No cast devices found (DLNA / Chromecast). Make sure the device is online and remote control is enabled.",
                ),
                p.mute,
            )),
        );
    } else {
        let mut list = div().flex().flex_col().gap(px(6.));
        for (idx, dev) in d.devices.iter().enumerate() {
            let enabled = !(d.busy || !d.can_cast);
            let id = format!("hifi-cast-device-{idx}");
            let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
            let hv = if enabled { hv } else { 0. };
            let sel = dev.active;
            let ki = c.beat.out(0.12 + idx as f32 * 0.04, 0.5);
            let row = press(
                id,
                dev.name.clone(),
                enabled,
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(twilight_ui::nova::rad(18.))
                    .bg(if sel { p.solid } else { mix(p.field, p.hover_field(), hv) })
                    .child(
                        div()
                            .size(px(32.))
                            .flex_shrink_0()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if sel { p.accent } else { mix(p.lift, p.wash, hv) })
                            .child(speaker(if sel { p.on } else { mix(p.mute, p.accent, hv) }, 16., 2, 1.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                hei(14., FontWeight::SEMIBOLD)
                                    .text_color(if sel { p.accent } else { p.ink })
                                    .truncate()
                                    .child(dev.name.clone()),
                            )
                            .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(dev.meta_label().to_owned())),
                    )
                    .child(if sel {
                        tick_mark(p.accent, 16., 1., 2.).into_any_element()
                    } else {
                        posed(arrow(mix(p.mute, p.accent, hv), 1.5).w(px(15.)).h(px(9.)).flex_shrink_0(), 1., 3. * hv, 0.)
                    }),
                cast(&d.on_action, CastDeckAction::CastTo(dev.usn.clone())),
            )
            .aria_selected(sel)
            .focus_visible(move |s| s.shadow(ring(accent)))
            .on_hover(track_hover(&over))
            .when(!enabled, |d| d.opacity(0.5));
            list = list.child(rise(div().w_full().child(row), ki, 8.));
        }
        body = body.child(list);
    }
    if let Some(err) = &d.error {
        body = body.child(caution(cast_error(err), &p));
    }
    body.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// 书签
// ---------------------------------------------------------------------------------------------

/// A small quiet text button for row actions.
#[allow(clippy::too_many_arguments)]
fn mini(id: String, label: &str, danger: bool, act: Act, p: &Pal, mo: &Mo, w: &mut Window, cx: &mut App) -> AnyElement {
    let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
    let tone = if danger { p.warn } else { p.accent };
    let accent = p.accent;
    press(
        id,
        label.to_owned(),
        true,
        div()
            .flex()
            .items_center()
            .h(px(28.))
            .px(px(10.))
            .rounded_full()
            .bg(mix(p.lift.opacity(0.), p.tint(tone), hv))
            .text_color(mix(p.mute, tone, hv))
            .child(hei(12., FontWeight::MEDIUM).whitespace_nowrap().child(label.to_owned())),
        act,
    )
    .flex_shrink_0()
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over))
    .into_any_element()
}

fn bookmarks(c: &Ctx, b: &HifiToolsBridge, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = c.p;
    let bm = &b.bookmarks;
    let bm_enabled = c.h.tools_enabled && bm.available;
    let editing_id = w.use_keyed_state("hifi-bm-edit-id", cx, |_, _| None::<String>);
    let editing_text = w.use_keyed_state("hifi-bm-edit-text", cx, |_, _| String::new());
    let cur_id = editing_id.read(cx).clone();
    let cur_text = editing_text.read(cx).clone();
    let count = if c.en() {
        format!("{} bookmark(s)", bm.items.len())
    } else {
        format!("{} 个书签", bm.items.len())
    };
    let add = pill(
        "hifi-bookmark-add",
        c.t("添加", "Add"),
        Pill::Solid,
        bm_enabled,
        tool(&b.on_action, HifiToolsAction::AddBookmark(None)),
        &p,
        &c.mo,
        w,
        cx,
    );
    let mut body = card(&p).child(head(
        4,
        c.t("书签", "Bookmarks"),
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(meta(count, &p))
                .child(add)
                .into_any_element(),
        ),
        &p,
    ));

    if let Some(error) = &bm.error {
        body = body.child(
            caution(
                if c.en() { format!("Resume position not saved: {error}") } else { format!("续播位置未保存：{error}") },
                &p,
            )
            .id("hifi-bookmark-save-error")
            .role(Role::Alert),
        );
    }

    if let Some(offer) = &bm.resume_offer {
        let at = format_tool_time(offer.position_seconds);
        let (hv_a, hv_d) = (
            hover("hifi-bookmark-resume-accept-nova-hover", &c.mo, w, cx),
            hover("hifi-bookmark-resume-dismiss-nova-hover", &c.mo, w, cx),
        );
        let ki = c.beat.out(0.1, 0.6);
        let banner = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(16.))
            .pr(px(8.))
            .py(px(8.))
            .rounded(twilight_ui::nova::rad(22.))
            .bg(p.accent)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(hei(12., FontWeight::MEDIUM).text_color(p.on.opacity(0.78)).child(c.t("上次听到", "Left off at")))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(6.))
                            .child(figure(twilight_ui::nova::title(22.), FontWeight::BOLD).text_color(p.on).child(at.clone()))
                            .child(
                                hei(12.5, FontWeight::SEMIBOLD)
                                    .text_color(p.on.opacity(0.85))
                                    .pb(px(1.))
                                    .child(if c.en() { format!("Resume from {at}") } else { format!("从 {at} 继续") }),
                            ),
                    ),
            )
            .child(posed(
                press(
                    "hifi-bookmark-resume-accept",
                    c.t("继续", "Resume"),
                    true,
                    div()
                        .flex()
                        .items_center()
                        .h(px(34.))
                        .px(px(15.))
                        .rounded_full()
                        .bg(p.on)
                        .text_color(p.accent)
                        .child(hei(13., FontWeight::BOLD).child(c.t("继续", "Resume"))),
                    tool(&b.on_action, HifiToolsAction::AcceptResumeOffer),
                )
                .flex_shrink_0()
                .on_hover(track_hover(&hv_a.0)),
                1. + 0.05 * hv_a.1,
                0.,
                0.,
            ))
            .child(
                press(
                    "hifi-bookmark-resume-dismiss",
                    c.t("忽略", "Dismiss"),
                    true,
                    div()
                        .flex()
                        .items_center()
                        .h(px(34.))
                        .px(px(13.))
                        .rounded_full()
                        .bg(p.on.opacity(0.12 + 0.12 * hv_d.1))
                        .text_color(p.on)
                        .child(hei(13., FontWeight::MEDIUM).child(c.t("忽略", "Dismiss"))),
                    tool(&b.on_action, HifiToolsAction::DismissResumeOffer),
                )
                .flex_shrink_0()
                .on_hover(track_hover(&hv_d.0)),
            );
        body = body.child(rise(banner, ki, 10.));
    }

    let (dur, pos) = if b.duration_sec > 0. {
        (b.duration_sec, b.position_sec)
    } else {
        (c.play.duration, c.play.position)
    };
    if !bm.items.is_empty() && dur > 0. {
        let pins: Vec<(f32, bool, f32)> = bm
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                (
                    (it.position_seconds / dur).clamp(0., 1.) as f32,
                    it.kind == BookmarkKind::Resume,
                    c.beat.out(0.14 + i as f32 * 0.035, 0.5),
                )
            })
            .collect();
        let rp = (pos / dur).clamp(0., 1.) as f32;
        let (track, accent, ink, lift) = (p.track(), p.accent, p.ink, p.lift);
        body = body.child(
            canvas(
                |_, _, _| (),
                move |bd, _, w, _| {
                    let o = (bd.origin.x.as_f32(), bd.origin.y.as_f32());
                    let wd = bd.size.width.as_f32();
                    let (y, pad) = (12., 6.);
                    let span = (wd - pad * 2.).max(1.);
                    bar(w, o, pad, wd - pad, y, 4., track);
                    bar(w, o, pad, pad + span * rp, y, 4., accent.opacity(0.32));
                    for &(r, resume, k) in &pins {
                        let x = pad + span * r;
                        dot(w, o, (x, y), 6. * k, lift);
                        dot(w, o, (x, y), 4.5 * k, accent);
                        if resume {
                            dot(w, o, (x, y), 2. * k, lift);
                        }
                    }
                    let x = pad + span * rp;
                    stroke_line(w, o, &[(x, y - 8.), (x, y + 8.)], false, 2., ink);
                },
            )
            .w_full()
            .h(px(24.)),
        );
    }

    if bm.items.is_empty() {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(14.))
                .py(px(14.))
                .rounded(twilight_ui::nova::rad(18.))
                .bg(p.field)
                .child(mark(4, p.mute.opacity(0.6), 14.))
                .child(
                    note(
                        if bm_enabled {
                            c.t("暂无书签，点击“添加”标记当前播放位置。", "No bookmarks yet. Click Add to mark the current position.")
                        } else {
                            c.t("当前曲目不可保存书签。", "Bookmarks cannot be saved for the current track.")
                        },
                        p.mute,
                    )
                    .flex_1()
                    .min_w_0(),
                ),
        );
    } else {
        let mut list = div().flex().flex_col().gap(px(6.));
        for (idx, it) in bm.items.iter().enumerate() {
            let ki = c.beat.out(0.16 + idx as f32 * 0.04, 0.5);
            let row: AnyElement = if cur_id.as_deref() == Some(it.id.as_str()) {
                editor(c, b, &it.id, &cur_text, &editing_id, &editing_text, w, cx)
            } else {
                entry(c, b, idx, it, &editing_id, &editing_text, w, cx)
            };
            list = list.child(rise(div().w_full().child(row), ki, 8.));
        }
        body = body.child(list);
    }
    body.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn entry(
    c: &Ctx,
    b: &HifiToolsBridge,
    idx: usize,
    it: &twilight_core::playback::PlaybackBookmark,
    editing_id: &gpui::Entity<Option<String>>,
    editing_text: &gpui::Entity<String>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = c.p;
    let jump_id = format!("hifi-bookmark-jump-{idx}");
    let (over, hv) = hover(format!("{jump_id}-nova-hover"), &c.mo, w, cx);
    let accent = p.accent;
    let resume = it.kind == BookmarkKind::Resume;
    let jump = press(
        jump_id,
        it.label.clone(),
        true,
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .pl(px(6.))
            .pr(px(4.))
            .py(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(28.))
                    .px(px(10.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(mix(p.wash, p.accent, hv))
                    .child(figure(12.5, FontWeight::SEMIBOLD).text_color(mix(p.accent, p.on, hv)).child(format_tool_time(it.position_seconds))),
            )
            .child(hei(13.5, FontWeight::MEDIUM).text_color(p.ink).flex_1().min_w_0().truncate().child(it.label.clone()))
            .when(resume, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .bg(p.tint(p.good))
                        .child(hei(11., FontWeight::SEMIBOLD).text_color(p.good).child(c.t("续播", "Resume"))),
                )
            }),
        tool(&b.on_action, HifiToolsAction::JumpBookmark(it.id.clone())),
    )
    .flex_1()
    .min_w_0()
    .rounded(twilight_ui::nova::rad(16.))
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over));

    let open_edit: Act = {
        let (edit_id, edit_text, id, label) = (editing_id.clone(), editing_text.clone(), it.id.clone(), it.label.clone());
        Rc::new(move |w, cx| {
            edit_id.update(cx, |s, _| *s = Some(id.clone()));
            edit_text.update(cx, |s, _| *s = label.clone());
            w.refresh();
        })
    };
    let rename = mini(format!("hifi-bookmark-rename-{idx}"), c.t("重命名", "Rename"), false, open_edit, &p, &c.mo, w, cx);
    let delete = mini(
        format!("hifi-bookmark-delete-{idx}"),
        c.t("删除", "Delete"),
        true,
        tool(&b.on_action, HifiToolsAction::RemoveBookmark(it.id.clone())),
        &p,
        &c.mo,
        w,
        cx,
    );
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .w_full()
        .pr(px(6.))
        .rounded(twilight_ui::nova::rad(18.))
        .bg(mix(p.field, p.hover_field(), hv))
        .child(jump)
        .child(rename)
        .child(delete)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn editor(
    c: &Ctx,
    b: &HifiToolsBridge,
    id: &str,
    text: &str,
    editing_id: &gpui::Entity<Option<String>>,
    editing_text: &gpui::Entity<String>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = c.p;
    let (change_text, submit_id, cancel_id) = (editing_text.clone(), editing_id.clone(), editing_id.clone());
    let submit = b.on_action.clone();
    let submit_bm = id.to_owned();
    let input = BohrInput::new("hifi-bookmark-rename-input", SharedString::from(text.to_owned()))
        .placeholder(c.t("书签名称", "Bookmark name"))
        .max_length(120)
        .select_on_mount(true)
        .on_change(move |v, _, cx| {
            change_text.update(cx, |s, cx| {
                *s = v;
                cx.notify();
            });
        })
        .on_submit(move |v, _, cx| {
            if let Some(f) = &submit {
                f(HifiToolsAction::RenameBookmark { id: submit_bm.clone(), label: v.to_string() }, cx);
            }
            submit_id.update(cx, |s, _| *s = None);
        })
        .on_cancel(move |_, cx| {
            cancel_id.update(cx, |s, _| *s = None);
        });

    let cancel: Act = {
        let edit_id = editing_id.clone();
        Rc::new(move |w, cx| {
            edit_id.update(cx, |s, _| *s = None);
            w.refresh();
        })
    };
    let save: Act = {
        let (edit_id, edit_text, cb, bm) = (editing_id.clone(), editing_text.clone(), b.on_action.clone(), id.to_owned());
        Rc::new(move |w, cx| {
            let label = edit_text.read(cx).to_string();
            if let Some(f) = &cb {
                f(HifiToolsAction::RenameBookmark { id: bm.clone(), label }, cx);
            }
            edit_id.update(cx, |s, _| *s = None);
            w.refresh();
        })
    };
    let row: Div = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(12.))
        .rounded(twilight_ui::nova::rad(20.))
        .bg(p.solid)
        .child(div().w_full().child(input))
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(pill("hifi-bookmark-rename-cancel", c.t("取消", "Cancel"), Pill::Ghost, true, cancel, &p, &c.mo, w, cx))
                .child(pill("hifi-bookmark-rename-save", c.t("保存", "Save"), Pill::Solid, true, save, &p, &c.mo, w, cx)),
        );
    row.into_any_element()
}
