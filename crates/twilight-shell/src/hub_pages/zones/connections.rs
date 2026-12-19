use super::*;

pub(super) fn render_bridge_host_card(
    model: &ZonesPageModel,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let f_uri = make_focus_handle("zone-bridge-uri", window, cx);
    let b_uri = actions.clone();
    let b_conn = actions.clone();
    let b_host = actions.clone();
    let b_rev = actions.clone();
    let b_copy = actions.clone();
    let b_out_local = actions.clone();
    let b_out_bridge = actions.clone();

    let rates = allowed_bridge_sample_rates(&model.bridge_host.wire_format);
    let using_bridge = model.bridge_main_output == "bridge";

    hub_card(pal)
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(
                            locale,
                            "本机输出与 Audio Bridge 输出桥",
                            "Local Output & Audio Bridge",
                        )),
                )
                .child(hub_badge(
                    if model.bridge_host.hosting {
                        if model.bridge_host.receiving {
                            l(locale, "正在接收", "Receiving")
                        } else {
                            l(locale, "等待连接", "Awaiting Connection")
                        }
                    } else if using_bridge {
                        l(locale, "输出桥已连接", "Bridge Connected")
                    } else {
                        l(locale, "本机输出", "Local Output")
                    },
                    if model.bridge_host.hosting || using_bridge {
                        HubBadgeTone::Success
                    } else {
                        HubBadgeTone::Neutral
                    },
                    pal,
                )),
        )
        .when(!model.bridge_host.hosting, |card| {
            card.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(zone_audit(
                        "zone-main-out-local",
                        BohrButton::new(
                            "zone-main-out-local-btn",
                            l(locale, "主会话：本机输出", "Main Session: Local Output"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(if !using_bridge {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy)
                            .on_click(move |_, _, _| {
                                b_out_local.emit(&ZonesAction::SelectMainOutput(false));
                            }),
                    ))
                    .when_some(model.bridge_paired_peer.clone(), |row, peer| {
                        row.child(zone_audit(
                            "zone-main-out-bridge",
                            BohrButton::new(
                                "zone-main-out-bridge-btn",
                                if locale.is_en() {
                                    format!("Main Session: Bridge · {peer}")
                                } else {
                                    format!("主会话：输出桥 · {peer}")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(if using_bridge {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy)
                            .on_click(move |_, _, _| {
                                b_out_bridge.emit(&ZonesAction::SelectMainOutput(true));
                            }),
                        ))
                    }),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().min_w_0().child(render_secret_input(
                    "zone-peer-in",
                    model.bridge_connect_input.clone(),
                    "twilight-bridge://host:port?token=...&fp=...",
                    model.busy || model.bridge_host.hosting,
                    f_uri,
                    pal,
                    window,
                    move |v, win, _| {
                        b_uri.emit(&ZonesAction::UpdateBridgeConnectUri(v));
                        win.refresh();
                    },
                    None,
                )))
                .child(zone_audit(
                    "zone-peer-connect",
                    BohrButton::new("zone-peer-connect-btn", l(locale, "连接", "Connect"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(
                            model.busy
                                || model.bridge_host.hosting
                                || model.bridge_connect_input.trim().is_empty(),
                        )
                        .on_click(move |_, _, _| b_conn.emit(&ZonesAction::ConnectBridge)),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(l(
                            locale,
                            "允许此电脑作为输出桥接收端",
                            "Allow this PC as Output Bridge receiver",
                        )),
                )
                .child(zone_audit(
                    "zone-host-switch",
                    BohrSwitch::new("zone-host-sw", model.bridge_host.hosting)
                        .disabled(model.busy || !model.bridge_host.supported)
                        .on_toggle(move |next, _, _| {
                            b_host.emit(&ZonesAction::ToggleBridgeHost(next))
                        }),
                )),
        )
        .child(
            div().flex().flex_wrap().gap(px(6.0)).children(
                [
                    ("float32-le", "PCM Float32"),
                    ("dop-int24-le", "DoP"),
                    ("dsd-int8-lsb1", "Native DSD"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (fmt, label))| {
                    let active = model.bridge_host.wire_format == fmt;
                    let bus = actions.clone();
                    zone_audit(
                        format!("br-fmt-{i}"),
                        BohrButton::new(format!("br-fmt-btn-{i}"), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Soft
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .disabled(model.busy || model.bridge_host.hosting)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::SetBridgeFormat(fmt.to_string()))
                            }),
                    )
                }),
            ),
        )
        .child(
            div().flex().flex_wrap().gap(px(6.0)).children(
                [
                    (1u8, l(locale, "单声道", "Mono")),
                    (2u8, l(locale, "双声道", "Stereo")),
                    (6u8, l(locale, "5.1 环绕", "5.1 Surround")),
                    (8u8, "7.1"),
                ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (ch, label))| {
                        let active = model.bridge_host.channels == ch;
                        let bus = actions.clone();
                        zone_audit(
                            format!("br-ch-{i}"),
                            BohrButton::new(format!("br-ch-btn-{i}"), label)
                                .size(BohrButtonSize::Sm)
                                .variant(if active {
                                    BohrButtonVariant::Soft
                                } else {
                                    BohrButtonVariant::Ghost
                                })
                                .disabled(model.busy || model.bridge_host.hosting)
                                .on_click(move |_, _, _| {
                                    bus.emit(&ZonesAction::SetBridgeChannels(ch))
                                }),
                        )
                    }),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .children(rates.iter().enumerate().map(|(i, &rate)| {
                    let active = model.bridge_host.sample_rate_hz == rate;
                    let bus = actions.clone();
                    let label = if rate >= 1_000_000 {
                        format!("{:.2}MHz", rate as f64 / 1_000_000.0)
                    } else if rate % 1000 == 0 {
                        format!("{}kHz", rate / 1000)
                    } else {
                        format!("{:.1}kHz", rate as f64 / 1000.0)
                    };
                    zone_audit(
                        format!("br-rate-{i}"),
                        BohrButton::new(format!("br-rate-btn-{i}"), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy || model.bridge_host.hosting)
                            .on_click(move |_, _, _| bus.emit(&ZonesAction::SetBridgeRate(rate))),
                    )
                })),
        )
        .when_some(model.bridge_host.invitation_uri.clone(), |this, uri| {
            let shown = if model.bridge_host.invitation_revealed {
                uri
            } else {
                "twilight-bridge://••••••••••••••••".to_string()
            };
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.0))
                            .text_color(pal.fg)
                            .child(shown),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(zone_audit(
                                "br-inv-rev",
                                BohrButton::new(
                                    "br-inv-rev-btn",
                                    if model.bridge_host.invitation_revealed {
                                        l(locale, "隐藏", "Hide")
                                    } else {
                                        l(locale, "显示", "Show")
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Ghost)
                                .on_click(move |_, _, _| {
                                    b_rev.emit(&ZonesAction::ToggleRevealInvitation)
                                }),
                            ))
                            .child(zone_audit(
                                "br-inv-cp",
                                BohrButton::new("br-inv-cp-btn", l(locale, "复制", "Copy"))
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        b_copy.emit(&ZonesAction::CopyInvitation)
                                    }),
                            )),
                    ),
            )
        })
        .into_any_element()
}

pub(super) fn render_cast_devices_card(
    model: &ZonesPageModel,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let b_scan = actions.clone();
    let b_disc = actions.clone();
    hub_card(pal)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(
                                    locale,
                                    "局域网投送设备 (DLNA / Chromecast)",
                                    "LAN Cast Devices (DLNA / Chromecast)",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "通过 SSDP 与 mDNS 发现同一局域网内的 DLNA / Chromecast 音箱与功放",
                                    "Discover DLNA / Chromecast speakers and receivers on your LAN via SSDP & mDNS",
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(model.active_cast_usn.is_some(), |row| {
                            row.child(zone_audit(
                                "zone-cast-disconnect",
                                BohrButton::new(
                                    "zone-cast-disc-btn",
                                    l(locale, "断开投送", "Disconnect Cast"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        b_disc.emit(&ZonesAction::DisconnectCast);
                                    }),
                            ))
                        })
                        .child(zone_audit(
                            "zone-cast-scan",
                            BohrButton::new(
                                "zone-cast-scan-btn",
                                if model.cast_scanning {
                                    l(locale, "正在扫描…", "Scanning…")
                                } else {
                                    l(locale, "扫描局域网投送设备", "Scan LAN Cast Devices")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(model.busy || model.cast_scanning)
                            .on_click(move |_, _, _| b_scan.emit(&ZonesAction::ScanCastDevices)),
                        )),
                ),
        )
        .child(if model.cast_devices.is_empty() {
            div()
                .p(px(12.0))
                .rounded(pal.radius_sm)
                .bg(pal.subtle_bg)
                .text_size(px(12.0))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "尚未发现投送设备，点击「扫描局域网投送设备」重新探测。",
                    "No cast devices discovered yet. Click \"Scan LAN Cast Devices\" to probe again.",
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(model.cast_devices.iter().enumerate().map(|(i, dev)| {
                    let usn = dev.usn.clone();
                    let bus = actions.clone();
                    div()
                        .p(px(10.0))
                        .rounded(pal.radius_md)
                        .bg(if dev.active {
                            pal.primary_soft
                        } else {
                            pal.subtle_bg
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.fg)
                                                .child(dev.friendly_name.clone()),
                                        )
                                        .child(hub_badge(
                                            dev.protocol.to_uppercase(),
                                            HubBadgeTone::Info,
                                            pal,
                                        )),
                                )
                                .child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(
                                    format!(
                                        "{} {}",
                                        dev.manufacturer,
                                        if dev.model_name.is_empty() {
                                            dev.host.as_deref().unwrap_or("")
                                        } else {
                                            &dev.model_name
                                        }
                                    ),
                                )),
                        )
                        .child(zone_audit(
                            format!("zone-cast-play-{i}"),
                            BohrButton::new(
                                format!("zone-cast-play-btn-{i}"),
                                if dev.active {
                                    l(locale, "投送中", "Casting")
                                } else {
                                    l(locale, "投送当前曲目", "Cast Current Track")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(if dev.active {
                                BohrButtonVariant::Soft
                            } else {
                                BohrButtonVariant::Primary
                            })
                            .disabled(model.busy || dev.active)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::CastToDevice(usn.clone()));
                            }),
                        ))
                }))
        })
        .into_any_element()
}

pub(super) fn render_remote_pairing_card(
    remote: &RemoteControlStatusModel,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let b_en = actions.clone();
    let b_pin = actions.clone();
    let b_ref = actions.clone();

    hub_card(pal)
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(
                                    locale,
                                    "手机与 Web 局域网遥控配对",
                                    "Mobile & Web LAN Remote Pairing",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(if locale.is_en() {
                                    format!(
                                        "{} · {} · {} connected",
                                        if remote.server_name.is_empty() {
                                            "This PC"
                                        } else {
                                            &remote.server_name
                                        },
                                        remote
                                            .port
                                            .map_or_else(|| "Stopped".into(), |p| format!("Port {p}")),
                                        remote.client_count
                                    )
                                } else {
                                    format!(
                                        "{} · {} · {} 已连接",
                                        if remote.server_name.is_empty() {
                                            "这台电脑"
                                        } else {
                                            &remote.server_name
                                        },
                                        remote
                                            .port
                                            .map_or_else(|| "未启动".into(), |p| format!("端口 {p}")),
                                        remote.client_count
                                    )
                                }),
                        ),
                )
                .child(zone_audit(
                    "remote-en-sw",
                    BohrSwitch::new("remote-en-sw-ctrl", remote.enabled).on_toggle(
                        move |next, _, _| b_en.emit(&ZonesAction::ToggleRemoteEnabled(next)),
                    ),
                )),
        )
        .when_some(remote.last_error.clone(), |row, err| {
            row.child(hub_banner(err, true, pal))
        })
        .when(remote.running, |row| {
            row.child(
                div()
                    .text_size(px(12.))
                    .text_color(pal.fg_muted)
                    .child(remote.discovery_status.clone()),
            )
        })
        .when(remote.running, |this| {
            this.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.0))
                    .when_some(remote.qr_data_uri.clone(), |row, uri| {
                        row.child(render_qr_preview_box(
                            "remote-pairing-qr",
                            Some(&uri),
                            "",
                            128.0,
                            pal,
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(8.0))
                            .min_w_0()
                            .when_some(remote.pin.clone(), |col, pin| {
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(l(locale, "配对 PIN:", "Pairing PIN:")),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(pal.radius_sm)
                                                .bg(pal.primary_soft)
                                                .border_1()
                                                .border_color(pal.primary_line)
                                                .text_size(px(18.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.primary)
                                                .child(pin),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .child(zone_audit(
                                        "rem-rot-pin",
                                        BohrButton::new(
                                            "rem-rot-pin-btn",
                                            l(locale, "轮换 PIN", "Rotate PIN"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, _, _| {
                                                b_pin.emit(&ZonesAction::RotateRemotePin);
                                            }),
                                    ))
                                    .child(zone_audit(
                                        "rem-ref",
                                        BohrButton::new(
                                            "rem-ref-btn",
                                            l(locale, "刷新状态", "Refresh Status"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, _, _| {
                                                b_ref.emit(&ZonesAction::RefreshRemoteStatus);
                                            }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(4.0))
                                    .children(remote.urls.iter().enumerate().map(|(i, url)| {
                                        let u = url.clone();
                                        let bus = actions.clone();
                                        zone_audit(
                                            format!("rem-url-{i}"),
                                            BohrButton::new(format!("rem-url-btn-{i}"), url.clone())
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Ghost)
                                                .on_click(move |_, _, _| {
                                                    bus.emit(&ZonesAction::CopyRemoteUrl(u.clone()));
                                                }),
                                        )
                                    })),
                            ),
                    ),
            )
            .children(remote.pairing_requests.iter().enumerate().map(|(i, req)| {
                let id_allow = req.id.clone();
                let id_deny = req.id.clone();
                let ba = actions.clone();
                let bd = actions.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(pal.radius_md)
                    .bg(pal.primary_soft)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(if locale.is_en() {
                                        format!("{} requested pairing", req.device_name)
                                    } else {
                                        format!("{} 请求配对", req.device_name)
                                    }),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                format!(
                                        "{}{}",
                                        req.address,
                                        req.verification_code
                                            .as_ref()
                                            .map_or_else(String::new, |c| if locale.is_en() {
                                                format!(" · Code {c}")
                                            } else {
                                                format!(" · 验证码 {c}")
                                            })
                                    ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(zone_audit(
                                format!("rem-allow-{i}"),
                                BohrButton::new(
                                    format!("rem-allow-btn-{i}"),
                                    l(locale, "允许", "Allow"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        ba.emit(&ZonesAction::DecidePairing {
                                            request_id: id_allow.clone(),
                                            allow: true,
                                        });
                                    }),
                            ))
                            .child(zone_audit(
                                format!("rem-deny-{i}"),
                                BohrButton::new(
                                    format!("rem-deny-btn-{i}"),
                                    l(locale, "拒绝", "Deny"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        bd.emit(&ZonesAction::DecidePairing {
                                            request_id: id_deny.clone(),
                                            allow: false,
                                        });
                                    }),
                            )),
                    )
            }))
            .children(remote.trusted_devices.iter().enumerate().map(|(i, dev)| {
                let did = dev.id.clone();
                let bus = actions.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(pal.radius_sm)
                    .bg(pal.subtle_bg)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg)
                            .child(dev.name.clone()),
                    )
                    .child(zone_audit(
                        format!("rem-rev-{i}"),
                        BohrButton::new(format!("rem-rev-btn-{i}"), l(locale, "撤销", "Revoke"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::RevokeRemoteDevice(did.clone()));
                            }),
                    ))
            }))
        })
        .into_any_element()
}
