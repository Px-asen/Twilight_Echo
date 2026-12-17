//! Everything that reaches beyond this computer: where the main session sounds and how this PC
//! receives as a bridge, phones and browsers that pair as remotes, and LAN cast receivers.
use super::*;
use crate::hifi_nova::kit::{retry, switch};

pub(super) fn section(nz: &Nz, beat: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &nz.p;
    let wide = nz.cw >= 820.;
    let bridge = bridge(nz, w, cx);
    let remote = remote(nz, w, cx);
    let cast = cast(nz, w, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(twilight_ui::nova::space(22.)))
        .w_full()
        .child(heading(
            p,
            2,
            nz.t("连接", "Connections"),
            Some(nz.t("输出桥 · 遥控 · 投送", "Bridge · Remote · Cast").into()),
            beat,
            Vec::new(),
        ))
        .child(rise(
            div()
                .flex()
                .items_stretch()
                .gap(px(18.))
                .w_full()
                .when(!wide, |d| d.flex_col())
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.08).child(bridge))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.92).child(remote)),
            beat.out(0.1, 0.9),
            22.,
        ))
        .child(rise(div().w_full().child(cast), beat.out(0.2, 0.9), 22.))
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Shared parts
// ---------------------------------------------------------------------------------------------

/// A quiet label above a group of choices.
fn label(p: &Pal, text: &str) -> Div {
    hei(12.5, FontWeight::BOLD).text_color(p.soft).child(text.to_owned())
}

/// A choice chip: filled with the accent when chosen, the fill easing in and a tick drawing on.
#[allow(clippy::too_many_arguments)]
fn choice(
    p: &Pal,
    mo: &Mo,
    id: String,
    text: String,
    chosen: bool,
    enabled: bool,
    act: Act,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (over, hv) = hover(format!("{id}-zn-hover"), mo, w, cx);
    let hv = if enabled { hv } else { 0. };
    let k = glide(format!("{id}-zn-on"), if chosen { 1. } else { 0. }, 0.32, mo, w, cx);
    let bg = mix(mix(p.field, p.hover_field(), hv), p.accent, k);
    let fg = mix(p.ink, p.on, k);
    let accent = p.accent;
    let body = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(34.))
        .px(px(14.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .child(fill())
        .when(k > 0.02, |d| d.child(tick_mark(fg, 12., k, 1.8)))
        .child(hei(13., FontWeight::SEMIBOLD).whitespace_nowrap().child(text.clone()));
    let el = press(id, text, enabled, body, act)
        .aria_selected(chosen)
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(!enabled, |d| d.opacity(if chosen { 0.7 } else { 0.42 }));
    posed(el, 1. + 0.04 * hv, 0., 0.)
}

fn rate_label(rate: u32) -> String {
    if rate >= 1_000_000 {
        format!("{:.2}MHz", f64::from(rate) / 1_000_000.)
    } else if rate % 1000 == 0 {
        format!("{}kHz", rate / 1000)
    } else {
        format!("{:.1}kHz", f64::from(rate) / 1000.)
    }
}

// ---------------------------------------------------------------------------------------------
// Bridge
// ---------------------------------------------------------------------------------------------

/// Two stations joined by a printed line; dots travel along it while sound is crossing over.
fn route(p: &Pal, from_right: bool, live: f32, phase: f32) -> AnyElement {
    let (ink, accent, track, page) = (p.mute, p.accent, p.track(), p.lift);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let bw = b.size.width.as_f32();
            let cy = 9.;
            let (x0, x1) = (9., bw - 9.);
            let mut x = x0 + 12.;
            let mut polys: Vec<Pts> = Vec::new();
            while x < x1 - 12. {
                polys.push(circle_pts(x, cy, 1.2, 8));
                x += 6.;
            }
            fill_polys(w, o, &polys, mix(track, accent, 0.5 * live));
            for n in 0..3 {
                let t = (phase * 0.5 + n as f32 / 3.).rem_euclid(1.);
                let t = if from_right { 1. - t } else { t };
                let px_ = x0 + 12. + (x1 - x0 - 24.) * t;
                dot(w, o, (px_, cy), 2.6, accent.opacity(live * (t * PI).sin().max(0.)));
            }
            for (cx_, on) in [(x0, !from_right || live > 0.5), (x1, from_right || live > 0.5)] {
                dot(w, o, (cx_, cy), 9., page);
                dot(w, o, (cx_, cy), 7., if on { accent } else { ink.opacity(0.6) });
            }
        },
    )
    .w_full()
    .h(px(18.))
    .into_any_element()
}

fn bridge(nz: &Nz, w: &mut Window, cx: &mut App) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let mo = &nz.mo;
    let host = &m.bridge_host;
    let using_bridge = m.bridge_main_output == "bridge";
    let (status, tone) = if host.hosting {
        if host.receiving {
            (nz.t("正在接收", "Receiving"), p.good)
        } else {
            (nz.t("等待连接", "Awaiting Connection"), p.good)
        }
    } else if using_bridge {
        (nz.t("输出桥已连接", "Bridge Connected"), p.good)
    } else {
        (nz.t("本机输出", "Local Output"), p.mute)
    };
    let live = glide(
        "zl-route-live",
        if (host.hosting && host.receiving) || (!host.hosting && using_bridge) { 1. } else { 0. },
        0.6,
        mo,
        w,
        cx,
    );
    let phase = drive("zl-route-phase", 0.8 * live, mo, w, cx);

    let mut card = panel(p).flex_1().child(panel_head(
        p,
        0,
        nz.t("本机输出与 Audio Bridge 输出桥", "Local Output & Audio Bridge"),
        nz.t(
            "决定主会话在哪里发声，或让这台电脑接收其他设备推来的音频",
            "Choose where the main session sounds, or let this PC receive audio from another device",
        ),
        Some(badge(status, tone, p).into_any_element()),
    ));

    // The route: this PC on the left, the bridge on the right.
    let here = nz.t("这台电脑", "This PC");
    let there = m.bridge_paired_peer.clone().unwrap_or_else(|| nz.t("输出桥", "Bridge").to_string());
    card = card.child(
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .py(px(14.))
            .rounded(twilight_ui::nova::rad(20.))
            .bg(p.field)
            .child(route(p, host.hosting, live, phase))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(hei(12.5, FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(here))
                    .child(
                        hei(12.5, FontWeight::MEDIUM)
                            .text_color(if using_bridge || host.hosting { p.ink } else { p.mute })
                            .truncate()
                            .child(if host.hosting { nz.t("推送端", "Sender").to_string() } else { there }),
                    ),
            ),
    );

    // Main session output, as a two-way switch with a sliding fill.
    if !host.hosting {
        let k = glide("zl-main-out", if using_bridge { 1. } else { 0. }, 0.42, mo, w, cx);
        let peer = m.bridge_paired_peer.clone();
        let seg = |id: &'static str,
                   text: String,
                   on: f32,
                   chosen: bool,
                   act: Option<Act>,
                   w: &mut Window,
                   cx: &mut App|
         -> AnyElement {
            let enabled = act.is_some() && !m.busy;
            let (over, hv) = hover(format!("{id}-zn-hover"), mo, w, cx);
            let hv = if enabled && !chosen { hv } else { 0. };
            let fg = mix(mix(p.mute, p.ink, hv), p.on, on);
            let body = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .h_full()
                .px(px(12.))
                .child(fill())
                .child(hei(13., FontWeight::BOLD).text_color(fg).truncate().child(text.clone()));
            match act {
                Some(act) => {
                    let accent = p.accent;
                    press(id, text, enabled, body, act)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .aria_selected(chosen)
                        .focus_visible(move |s| s.shadow(ring(accent)))
                        .on_hover(track_hover(&over))
                        .into_any_element()
                }
                None => body.flex_1().min_w_0().into_any_element(),
            }
        };
        let local = seg(
            "zone-main-out-local",
            nz.t("主会话：本机输出", "Main Session: Local Output").into(),
            1. - k,
            !using_bridge,
            Some(nz.act(ZonesAction::SelectMainOutput(false))),
            w,
            cx,
        );
        let far = match peer {
            Some(peer) => seg(
                "zone-main-out-bridge",
                if nz.en() { format!("Main Session: Bridge · {peer}") } else { format!("主会话：输出桥 · {peer}") },
                k,
                using_bridge,
                Some(nz.act(ZonesAction::SelectMainOutput(true))),
                w,
                cx,
            ),
            None => seg(
                "zone-main-out-none",
                nz.t("尚未配对输出桥", "No bridge paired").into(),
                0.,
                false,
                None,
                w,
                cx,
            ),
        };
        let accent = p.accent;
        card = card.child(
            div()
                .h(px(46.))
                .p(px(4.))
                .rounded_full()
                .bg(p.field)
                .when(m.busy, |d| d.opacity(0.6))
                .child(
                    div()
                        .relative()
                        .flex()
                        .size_full()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(gpui::relative(0.5 * k))
                                .w(gpui::relative(0.5))
                                .rounded_full()
                                .bg(accent),
                        )
                        .child(local)
                        .child(far),
                ),
        );
    }

    // Invitation link from a bridge.
    let f_uri = make_focus_handle("zone-bridge-uri", w, cx);
    let focused = f_uri.is_focused(w);
    let uri_off = m.busy || host.hosting;
    let bus = nz.a.clone();
    let input = BohrInput::new(ElementId::Name("zone-peer-in".into()), m.bridge_connect_input.clone())
        .masked(true)
        .placeholder("twilight-bridge://host:port?token=...&fp=...")
        .disabled(uri_off)
        .track_focus(f_uri)
        .font_size(13.)
        .on_change(move |v, w, _| {
            bus.emit(&ZonesAction::UpdateBridgeConnectUri(v));
            w.refresh();
        })
        .h(px(40.))
        .w_full()
        .border_0()
        .bg(gpui::transparent_black())
        .px(px(2.))
        .rounded_none();
    card = card.child(
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(label(p, nz.t("连接到输出桥", "Connect to a Bridge")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .flex_1()
                            .min_w_0()
                            .h(px(44.))
                            .pl(px(16.))
                            .pr(px(8.))
                            .rounded_full()
                            .bg(p.field)
                            .border_1()
                            .border_color(if focused { p.accent.opacity(0.7) } else { p.hair })
                            .when(uri_off, |d| d.opacity(0.55))
                            .child(lead_mark(Lead::Link, if focused { p.accent } else { p.mute }, if focused { 1. } else { 0. }))
                            .child(zone_audit("zone-peer-in", input).flex_1().min_w_0()),
                    )
                    .child(button(
                        p,
                        mo,
                        "zone-peer-connect",
                        nz.t("连接", "Connect"),
                        Tone::Solid,
                        None,
                        !(m.busy || host.hosting || m.bridge_connect_input.trim().is_empty()),
                        nz.act(ZonesAction::ConnectBridge),
                        w,
                        cx,
                    )),
            ),
    );

    // Receiving as a bridge.
    let host_sub = if !host.supported {
        nz.t("此设备暂不支持作为接收端", "This device cannot receive as a bridge")
    } else if host.hosting && host.receiving {
        nz.t("正在接收来自推送端的音频", "Receiving audio from the sender")
    } else if host.hosting {
        nz.t("已开启，等待推送端连接", "On, waiting for a sender to connect")
    } else {
        nz.t("开启后，其他设备可以把音频推送到这台电脑", "When on, other devices can send audio to this PC")
    };
    card = card.child(switch_row(
        "zone-host-switch",
        nz.t("允许此电脑作为输出桥接收端", "Allow this PC as Output Bridge receiver"),
        host_sub,
        host.hosting,
        !m.busy && host.supported,
        nz.act(ZonesAction::ToggleBridgeHost(!host.hosting)),
        p,
        mo,
        w,
        cx,
    ));

    // Wire format, channels and rate.
    let fixed = m.busy || host.hosting;
    let mut formats = div().flex().flex_wrap().gap(px(8.));
    for (i, (fmt, text)) in [("float32-le", "PCM Float32"), ("dop-int24-le", "DoP"), ("dsd-int8-lsb1", "Native DSD")]
        .into_iter()
        .enumerate()
    {
        formats = formats.child(choice(
            p,
            mo,
            format!("br-fmt-{i}"),
            text.into(),
            host.wire_format == fmt,
            !fixed,
            nz.act(ZonesAction::SetBridgeFormat(fmt.to_string())),
            w,
            cx,
        ));
    }
    let mut channels = div().flex().flex_wrap().gap(px(8.));
    for (i, (ch, text)) in [
        (1u8, nz.t("单声道", "Mono")),
        (2u8, nz.t("双声道", "Stereo")),
        (6u8, nz.t("5.1 环绕", "5.1 Surround")),
        (8u8, "7.1"),
    ]
    .into_iter()
    .enumerate()
    {
        channels = channels.child(choice(
            p,
            mo,
            format!("br-ch-{i}"),
            text.into(),
            host.channels == ch,
            !fixed,
            nz.act(ZonesAction::SetBridgeChannels(ch)),
            w,
            cx,
        ));
    }
    let mut rates = div().flex().flex_wrap().gap(px(8.));
    for (i, &rate) in allowed_bridge_sample_rates(&host.wire_format).iter().enumerate() {
        rates = rates.child(choice(
            p,
            mo,
            format!("br-rate-{i}"),
            rate_label(rate),
            host.sample_rate_hz == rate,
            !fixed,
            nz.act(ZonesAction::SetBridgeRate(rate)),
            w,
            cx,
        ));
    }
    card = card.child(
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().flex_col().gap(px(8.)).child(label(p, nz.t("传输格式", "Wire Format"))).child(formats))
            .child(div().flex().flex_col().gap(px(8.)).child(label(p, nz.t("声道", "Channels"))).child(channels))
            .child(div().flex().flex_col().gap(px(8.)).child(label(p, nz.t("采样率", "Sample Rate"))).child(rates)),
    );

    if let Some(uri) = host.invitation_uri.clone() {
        let revealed = host.invitation_revealed;
        let shown = if revealed { uri } else { "twilight-bridge://••••••••••••••••".to_string() };
        let t = run("zl-inv-reveal", signature(revealed), w, cx);
        let k = nz.ease(t, 0.5);
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(16.))
                .rounded(twilight_ui::nova::rad(20.))
                .bg(p.paper)
                .child(label(p, nz.t("邀请链接", "Invitation Link")))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            figure(12.5, FontWeight::MEDIUM)
                                .flex_1()
                                .min_w(px(160.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_color(p.ink)
                                .opacity(0.35 + 0.65 * k)
                                .child(shown),
                        )
                        .child(button(
                            p,
                            mo,
                            "br-inv-rev",
                            if revealed { nz.t("隐藏", "Hide") } else { nz.t("显示", "Show") },
                            Tone::Ghost,
                            Some(Lead::Eye(!revealed)),
                            true,
                            nz.act(ZonesAction::ToggleRevealInvitation),
                            w,
                            cx,
                        ))
                        .child(button(
                            p,
                            mo,
                            "br-inv-cp",
                            nz.t("复制", "Copy"),
                            Tone::Soft,
                            Some(Lead::Copy),
                            true,
                            nz.act(ZonesAction::CopyInvitation),
                            w,
                            cx,
                        )),
                ),
        );
    }
    card.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Remote pairing
// ---------------------------------------------------------------------------------------------

/// Four corner brackets around the code that breathe in and out.
fn brackets(color: Hsla, breathe: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let d = 2. + 3. * breathe;
            let l = 18.;
            for (x, y, sx, sy) in [(0., 0., 1., 1.), (bw, 0., -1., 1.), (0., bh, 1., -1.), (bw, bh, -1., -1.)] {
                let (x, y) = (x - sx * d, y - sy * d);
                stroke_line(w, o, &[(x, y + sy * l), (x, y), (x + sx * l, y)], false, 2.4, color);
            }
        },
    )
}

fn remote(nz: &Nz, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &nz.p;
    let mo = &nz.mo;
    let r = &nz.m.remote;
    let sub = if nz.en() {
        format!(
            "{} · {} · {} connected",
            if r.server_name.is_empty() { "This PC" } else { &r.server_name },
            r.port.map_or_else(|| "Stopped".into(), |port| format!("Port {port}")),
            r.client_count
        )
    } else {
        format!(
            "{} · {} · {} 已连接",
            if r.server_name.is_empty() { "这台电脑" } else { &r.server_name },
            r.port.map_or_else(|| "未启动".into(), |port| format!("端口 {port}")),
            r.client_count
        )
    };
    let k = glide("zl-remote-on", if r.enabled { 1. } else { 0. }, 0.34, mo, w, cx);
    let (over, hv) = hover("remote-en-sw-zn-hover", mo, w, cx);
    let accent = p.accent;
    let toggle = press(
        "remote-en-sw",
        nz.t("局域网遥控", "LAN Remote"),
        true,
        div().relative().flex().items_center().child(fill()).child(switch(k, true, p, p.accent, 28.)),
        nz.act(ZonesAction::ToggleRemoteEnabled(!r.enabled)),
    )
    .aria_selected(r.enabled)
    .focus_visible(move |s| s.shadow(ring(accent)))
    .on_hover(track_hover(&over));
    let mut card = panel(p).flex_1().child(panel_head(
        p,
        3,
        nz.t("手机与 Web 局域网遥控配对", "Mobile & Web LAN Remote Pairing"),
        sub,
        Some(posed(toggle, 1. + 0.04 * hv, 0., 0.)),
    ));
    if let Some(err) = r.last_error.clone() {
        card = card.child(caution(err, p));
    }
    if !r.running {
        let spin = drive("zl-remote-idle", 0.06, mo, w, cx);
        return card
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .py(px(26.))
                    .child(
                        div()
                            .relative()
                            .size(px(60.))
                            .child(hollow(p.mute.opacity(0.7), 60., spin, 1.5))
                            .child(div().absolute().inset_0().flex().items_center().justify_center().child(mark(3, p.mute, 16.))),
                    )
                    .child(hei(14.5, FontWeight::SEMIBOLD).text_color(p.ink).child(nz.t("遥控未开启", "Remote is off")))
                    .child(note(
                        nz.t("开启后，用手机扫码即可遥控这台电脑上的播放", "Turn it on, then scan with your phone to control playback here"),
                        p.mute,
                    )),
            )
            .into_any_element();
    }
    if !r.discovery_status.is_empty() {
        card = card.child(note(r.discovery_status.clone(), p.mute));
    }

    // Code, PIN and addresses.
    let breathe = 0.5 + 0.5 * (drive("zl-qr-breathe", 0.35, mo, w, cx) * TAU).sin();
    let qr = r.qr_data_uri.clone().filter(|u| !u.trim().is_empty()).map(|uri| {
        div()
            .relative()
            .size(px(148.))
            .flex_shrink_0()
            .p(px(8.))
            .child(brackets(p.accent, if mo.on { breathe } else { 0.5 }).absolute().inset_0())
            .child(
                div()
                    .id("remote-pairing-qr")
                    .size_full()
                    .p(px(8.))
                    .rounded(twilight_ui::nova::rad(16.))
                    .bg(gpui::white())
                    .child(img(resolve_image_source(&uri)).size_full().object_fit(ObjectFit::Contain)),
            )
    });
    let pin = r.pin.clone().map(|pin| {
        let since = run("zl-pin", signature(&pin), w, cx);
        let mut tiles = div().flex().gap(px(6.));
        for (i, ch) in pin.chars().enumerate() {
            let pop = if mo.on {
                let x = ((since - 0.05 * i as f32) / 0.5).clamp(0., 1.);
                if x < 1. {
                    mo.want.set(true);
                }
                back(x).max(0.01)
            } else {
                1.
            };
            tiles = tiles.child(posed(
                div()
                    .w(px(36.))
                    .h(px(46.))
                    .rounded(twilight_ui::nova::rad(12.))
                    .bg(p.wash)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(figure(24., FontWeight::BOLD).text_color(p.accent).child(ch.to_string())),
                pop,
                0.,
                0.,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label(p, nz.t("配对 PIN", "Pairing PIN")))
            .child(tiles)
    });
    let mut urls = div().flex().flex_col().items_start().gap(px(6.));
    for (i, url) in r.urls.iter().enumerate() {
        urls = urls.child(button(
            p,
            mo,
            format!("rem-url-{i}"),
            url.clone(),
            Tone::Ghost,
            Some(Lead::Copy),
            true,
            nz.act(ZonesAction::CopyRemoteUrl(url.clone())),
            w,
            cx,
        ));
    }
    let info_col = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .flex_1()
        .min_w(px(200.))
        .when_some(pin, |d, el| d.child(el))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(button(
                    p,
                    mo,
                    "rem-rot-pin",
                    nz.t("轮换 PIN", "Rotate PIN"),
                    Tone::Soft,
                    None,
                    true,
                    nz.act(ZonesAction::RotateRemotePin),
                    w,
                    cx,
                ))
                .child(button(
                    p,
                    mo,
                    "rem-ref",
                    nz.t("刷新状态", "Refresh Status"),
                    Tone::Ghost,
                    None,
                    true,
                    nz.act(ZonesAction::RefreshRemoteStatus),
                    w,
                    cx,
                )),
        )
        .when(!r.urls.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(p, nz.t("网页地址 · 点按复制", "Web Address · Tap to Copy")))
                    .child(urls),
            )
        });
    card = card.child(
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(20.))
            .when_some(qr, |d, q| d.child(q))
            .child(info_col),
    );

    // Requests waiting for a decision, then devices already trusted.
    let ping = drive("zl-req-ping", 0.7, mo, w, cx).rem_euclid(1.);
    for (i, req) in r.pairing_requests.iter().enumerate() {
        let detail = format!(
            "{}{}",
            req.address,
            req.verification_code.as_ref().map_or_else(String::new, |c| if nz.en() {
                format!(" · Code {c}")
            } else {
                format!(" · 验证码 {c}")
            })
        );
        let dot_el = div()
            .relative()
            .size(px(10.))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(p.accent.opacity(0.5 * (1. - ping))),
            )
            .child(div().absolute().inset_0().m(px(2.)).rounded_full().bg(p.accent));
        let dot_el = posed(dot_el, 1., 0., 0.);
        card = card.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(16.))
                .py(px(12.))
                .rounded(twilight_ui::nova::rad(20.))
                .bg(p.wash)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .min_w_0()
                        .child(dot_el)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(if nz.en() {
                                    format!("{} requested pairing", req.device_name)
                                } else {
                                    format!("{} 请求配对", req.device_name)
                                }))
                                .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(detail)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(button(
                            p,
                            mo,
                            format!("rem-allow-{i}"),
                            nz.t("允许", "Allow"),
                            Tone::Solid,
                            None,
                            true,
                            nz.act(ZonesAction::DecidePairing { request_id: req.id.clone(), allow: true }),
                            w,
                            cx,
                        ))
                        .child(button(
                            p,
                            mo,
                            format!("rem-deny-{i}"),
                            nz.t("拒绝", "Deny"),
                            Tone::Danger,
                            None,
                            true,
                            nz.act(ZonesAction::DecidePairing { request_id: req.id.clone(), allow: false }),
                            w,
                            cx,
                        )),
                ),
        );
    }
    if !r.trusted_devices.is_empty() {
        let mut list = div().flex().flex_col().gap(px(4.));
        for (i, dev) in r.trusted_devices.iter().enumerate() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .pl(px(14.))
                    .pr(px(4.))
                    .py(px(4.))
                    .rounded(twilight_ui::nova::rad(18.))
                    .bg(p.field)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .min_w_0()
                            .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(p.good))
                            .child(hei(13.5, FontWeight::MEDIUM).text_color(p.ink).truncate().child(dev.name.clone())),
                    )
                    .child(button(
                        p,
                        mo,
                        format!("rem-rev-{i}"),
                        nz.t("撤销", "Revoke"),
                        Tone::Ghost,
                        None,
                        true,
                        nz.act(ZonesAction::RevokeRemoteDevice(dev.id.clone())),
                        w,
                        cx,
                    )),
            );
        }
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label(p, nz.t("已信任的设备", "Trusted Devices")))
                .child(list),
        );
    }
    card.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Cast
// ---------------------------------------------------------------------------------------------

/// A dotted radar: rings that widen outward, and a sweep that turns while scanning.
fn radar(p: &Pal, phase: f32, sweep: f32, scanning: f32) -> AnyElement {
    let (ink, accent) = (p.mute, p.accent);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let (cx_, cy) = (bw / 2., bh / 2.);
            let max_r = bh / 2. - 2.;
            for ring in 0..3 {
                let f = (phase + ring as f32 / 3.).rem_euclid(1.);
                let r = 10. + (max_r - 10.) * f;
                let n = (r * 0.7) as usize + 10;
                let polys: Vec<Pts> = (0..n)
                    .map(|i| {
                        let a = i as f32 / n as f32 * TAU;
                        circle_pts(cx_ + r * a.cos(), cy + r * a.sin(), 1.1, 6)
                    })
                    .collect();
                fill_polys(w, o, &polys, mix(ink, accent, scanning).opacity(0.55 * (1. - f)));
            }
            if scanning > 0.01 {
                let a = sweep * TAU;
                for s in 0..10 {
                    let back_a = a - s as f32 * 0.06;
                    let pts = vec![
                        (cx_, cy),
                        (cx_ + max_r * back_a.cos(), cy + max_r * back_a.sin()),
                        (cx_ + max_r * (back_a - 0.06).cos(), cy + max_r * (back_a - 0.06).sin()),
                    ];
                    fill_polys(w, o, &[pts], accent.opacity(scanning * 0.22 * (1. - s as f32 / 10.)));
                }
            }
            dot(w, o, (cx_, cy), 6., mix(ink, accent, scanning));
        },
    )
    .w_full()
    .h(px(120.))
    .into_any_element()
}

fn cast(nz: &Nz, w: &mut Window, cx: &mut App) -> AnyElement {
    let (m, p) = (nz.m, &nz.p);
    let mo = &nz.mo;
    let scanning = glide("zl-cast-scan", if m.cast_scanning { 1. } else { 0. }, 0.5, mo, w, cx);
    let spin = drive("zl-cast-spin", 1.1 * scanning, mo, w, cx);

    // The scan button: its arrow turns while a scan runs.
    let scan_enabled = !(m.busy || m.cast_scanning);
    let scan_label = if m.cast_scanning {
        nz.t("正在扫描…", "Scanning…")
    } else {
        nz.t("扫描局域网投送设备", "Scan LAN Cast Devices")
    };
    let (over, hv) = hover("zone-cast-scan-zn-hover", mo, w, cx);
    let hv = if scan_enabled { hv } else { 0. };
    let accent = p.accent;
    let fg = mix(p.accent, p.on, hv);
    let scan_body = div()
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(40.))
        .pl(px(14.))
        .pr(px(18.))
        .rounded_full()
        .bg(mix(p.wash, p.accent, hv))
        .text_color(fg)
        .child(fill())
        .child(retry(fg, 15., spin * TAU + hv * 0.6))
        .child(hei(13.5, FontWeight::BOLD).whitespace_nowrap().child(scan_label));
    let scan = press("zone-cast-scan", scan_label, scan_enabled, scan_body, nz.act(ZonesAction::ScanCastDevices))
        .flex_shrink_0()
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .when(!scan_enabled && !m.cast_scanning, |d| d.opacity(0.45));
    let mut tools = div().flex().items_center().flex_wrap().gap(px(10.));
    if m.active_cast_usn.is_some() {
        tools = tools.child(button(
            p,
            mo,
            "zone-cast-disconnect",
            nz.t("断开投送", "Disconnect Cast"),
            Tone::Danger,
            Some(Lead::Cross),
            true,
            nz.act(ZonesAction::DisconnectCast),
            w,
            cx,
        ));
    }
    tools = tools.child(posed(scan, 1. + 0.03 * hv, 0., 0.));

    let mut card = panel(p).child(
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap(px(14.))
            .w_full()
            .child(
                panel_head(
                    p,
                    2,
                    nz.t("局域网投送设备 (DLNA / Chromecast)", "LAN Cast Devices (DLNA / Chromecast)"),
                    nz.t(
                        "通过 SSDP 与 mDNS 发现同一局域网内的 DLNA / Chromecast 音箱与功放",
                        "Discover DLNA / Chromecast speakers and receivers on your LAN via SSDP & mDNS",
                    ),
                    None,
                )
                .flex_1()
                .min_w(px(260.)),
            )
            .child(tools),
    );

    if m.cast_devices.is_empty() {
        let phase = drive("zl-radar", 0.22 + 0.4 * scanning, mo, w, cx);
        card = card.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .py(px(6.))
                .child(div().w(px(240.)).max_w_full().child(radar(p, phase, spin * 0.6, scanning)))
                .child(note(
                    nz.t(
                        "尚未发现投送设备，点击「扫描局域网投送设备」重新探测。",
                        "No cast devices discovered yet. Click \"Scan LAN Cast Devices\" to probe again.",
                    ),
                    p.mute,
                )),
        );
    } else {
        let mut grid = div().flex().flex_wrap().gap(px(12.)).w_full();
        for (i, dev) in m.cast_devices.iter().enumerate() {
            let on = glide(format!("zl-cast-on-{i}"), if dev.active { 1. } else { 0. }, 0.5, mo, w, cx);
            let pulse = drive(format!("zl-cast-pulse-{i}"), 0.8 * on, mo, w, cx);
            let waves = if on > 0.5 { 1 + ((pulse * 3.) as usize % 3) } else { 2 };
            let sub = format!(
                "{} {}",
                dev.manufacturer,
                if dev.model_name.is_empty() { dev.host.as_deref().unwrap_or("") } else { &dev.model_name }
            );
            let action: AnyElement = if dev.active {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(40.))
                    .px(px(16.))
                    .rounded_full()
                    .bg(p.accent)
                    .child(
                        press(
                            format!("zone-cast-play-{i}"),
                            nz.t("投送中", "Casting"),
                            false,
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(fill())
                                .child(speaker(p.on, 15., waves, 1.))
                                .child(hei(13.5, FontWeight::BOLD).text_color(p.on).child(nz.t("投送中", "Casting"))),
                            Rc::new(|_: &mut Window, _: &mut App| {}),
                        ),
                    )
                    .into_any_element()
            } else {
                button(
                    p,
                    mo,
                    format!("zone-cast-play-{i}"),
                    nz.t("投送当前曲目", "Cast Current Track"),
                    Tone::Solid,
                    None,
                    !m.busy,
                    nz.act(ZonesAction::CastToDevice(dev.usn.clone())),
                    w,
                    cx,
                )
            };
            let tile = div()
                .flex()
                .items_center()
                .gap(px(14.))
                .flex_1()
                .min_w(px(300.))
                .px(px(16.))
                .py(px(14.))
                .rounded(twilight_ui::nova::rad(22.))
                .bg(mix(p.field, p.wash, on))
                .child(
                    div()
                        .size(px(46.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(p.lift, p.accent, on))
                        .child(speaker(mix(p.soft, p.on, on), 20., waves, 1.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .min_w_0()
                                .child(hei(14., FontWeight::BOLD).text_color(p.ink).truncate().child(dev.friendly_name.clone()))
                                .child(badge(dev.protocol.to_uppercase(), info(p), p)),
                        )
                        .child(hei(12., FontWeight::NORMAL).text_color(p.mute).truncate().child(sub)),
                )
                .child(action);
            grid = grid.child(tile);
        }
        card = card.child(grid);
    }
    card.into_any_element()
}
