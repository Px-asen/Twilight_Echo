use super::*;
use crate::theme_cx::ActiveThemeState;
use gpui::{Entity, FocusHandle, MouseButton};

type RemoteAction = Rc<dyn Fn(&mut Window, &mut App)>;

fn action_button(
    id: String,
    label: String,
    busy: bool,
    link: bool,
    pal: &WorkspacePalette,
    action: RemoteAction,
) -> impl IntoElement {
    let ink = if pal.is_dark {
        rgb(0xf7f7f2)
    } else {
        rgb(0x1a1a1a)
    };
    let background = if pal.is_dark {
        rgb(0x252525)
    } else {
        rgb(0xeef0f3)
    };
    let hover = pal.hover_bg;
    let ring = pal.primary;
    let audit = id.clone();
    div()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(id))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .when(!link, |d| {
            d.min_h(px(34.))
                .px(px(14.))
                .rounded(px(999.))
                .bg(background)
        })
        .text_size(px(14.))
        .line_height(px(19.))
        .font_weight(FontWeight::NORMAL)
        .text_color(if link { pal.primary } else { ink.into() })
        .when(busy, |d| d.opacity(0.5))
        .when(!busy, |d| {
            d.focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_1().border_color(ring))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, a| action(w, a))
        })
        .child(div().when(link, |d| d.underline()).child(label))
}

fn disclosure(
    id: String,
    label: &'static str,
    open: bool,
    focus: FocusHandle,
    action: RemoteAction,
    pal: &WorkspacePalette,
) -> impl IntoElement {
    let mouse = focus.clone();
    let ring = pal.primary;
    div()
        .on_children_prepainted(|b, _, cx| crate::audit::record("remote-manual".into(), b, cx))
        .id(SharedString::from(id))
        .focusable()
        .track_focus(&focus)
        .tab_stop(true)
        .role(gpui::Role::Button)
        .aria_label(label)
        .aria_expanded(open)
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(14.))
        .line_height(px(19.))
        .focus_visible(move |s| s.border_1().border_color(ring))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&mouse, cx))
        .on_click(move |_, w, cx| action(w, cx))
        .child(div().text_size(px(10.)).child(if open { "▼" } else { "▶" }))
        .child(label)
}

impl SettingsPageView {
    pub(super) fn remote_connections_panel(
        &self,
        pal: &WorkspacePalette,
        ext_open: bool,
        manual_open: bool,
        ui: Entity<ConnectionsUiState>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let c = &self.model.connections;
        let ink = if pal.is_dark {
            rgb(0xf7f7f2)
        } else {
            rgb(0x1a1a1a)
        };
        let muted = if pal.is_dark {
            rgb(0x9b9b9b)
        } else {
            rgb(0x6b7280)
        };
        let border = Hsla::from(ink).opacity(0.08);
        let tone = ActiveThemeState::try_global(cx);
        let substatus = tone
            .map(|t| t.tokens.color("settings.text.muted"))
            .unwrap_or(muted.into());
        let callback = self.actions.on_connections.clone();
        let emit = |command: ConnectionsSettingsCommand| -> RemoteAction {
            let cb = callback.clone();
            Rc::new(move |w, cx| {
                if let Some(cb) = &cb {
                    cb(command.clone(), w, cx)
                }
            })
        };
        let title = |text: String| {
            div()
                .text_size(px(15.))
                .line_height(px(21.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(text)
        };
        let detail = |text: String| {
            div()
                .text_size(px(12.))
                .line_height(px(19.8))
                .text_color(muted)
                .child(text)
        };
        let small = |text: String| {
            div()
                .mt(px(3.2))
                .text_size(px(12.))
                .line_height(px(19.8))
                .text_color(substatus)
                .child(text)
        };
        let summary = if locale.is_en() {
            format!(
                "Discord: {} · Remote Control: {}",
                discord_status_text(c, locale),
                if c.remote_control_enabled { "On" } else { "Off" }
            )
        } else {
            format!(
                "Discord：{} · 远程控制：{}",
                discord_status_text(c, locale),
                if c.remote_control_enabled {
                    "已开启"
                } else {
                    "已关闭"
                }
            )
        };
        let attention = if !c.remote_error.is_empty() {
            c.remote_error.clone()
        } else if !c.discord_error.is_empty() {
            c.discord_error.clone()
        } else if c.remote_busy {
            crate::l(locale, "正在更新远程连接…", "Updating remote connection…").into()
        } else {
            String::new()
        };
        let ext_ui = ui.clone();
        let ext_cb = callback.clone();
        let external_focus = window
            .use_keyed_state("remote-external-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let mut card = div()
            .w_full()
            .rounded(px(14.))
            .border_1()
            .border_color(border)
            .bg(Hsla::from(ink).opacity(0.03))
            .child(
                div()
                    .id(SharedString::from(format!("{}-ext-disc", self.id)))
                    .focusable()
                    .track_focus(&external_focus.tab_stop(true))
                    .tab_stop(true)
                    .role(gpui::Role::Button)
                    .aria_label(crate::l(locale, "社交与远程控制", "Social & Remote Control"))
                    .aria_expanded(ext_open)
                    .px(px(16.))
                    .py(px(14.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| {
                        ext_ui.update(cx, |s, _| s.local_ext_open = !ext_open);
                        if let Some(cb) = &ext_cb {
                            cb(
                                ConnectionsSettingsCommand::ToggleExternalConnections(!ext_open),
                                w,
                                cx,
                            )
                        }
                        w.refresh()
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(19.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "社交与远程控制", "Social & Remote Control")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(19.2))
                                    .text_color(muted)
                                    .child(summary),
                            )
                            .when(!attention.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(19.2))
                                        .text_color(pal.warning)
                                        .child(attention),
                                )
                            }),
                    )
                    .child(prime_icon(
                        if ext_open {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        px(14.),
                        muted,
                    )),
            );
        if !ext_open {
            return card.child(self.disclosure("external-connections",None));
        }
        let on_discord = self.actions.on_toggle_bool.clone();
        let on_remote = callback.clone();
        let mut body=div().p(px(16.)).border_t_1().border_color(border).flex().flex_col()
            .child(div().mt(px(4.)).mb(px(16.)).text_size(px(13.)).line_height(px(21.45)).text_color(muted).child(crate::l(locale, "需要分享听歌状态，或从同一局域网的手机控制播放时展开。", "Expand to share listening status or control playback from a phone on the same LAN.")))
            .child(div().mb(px(14.)).text_size(px(14.)).line_height(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(crate::l(locale, "社交与远程控制", "Social & Remote Control")))
            .child(self.target("discord",div().px(px(16.)).py(px(14.)).border_b_1().border_color(border).flex().items_center().justify_between().gap(px(24.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                    .child(div().flex().items_center().gap(px(6.)).child(title("Discord Rich Presence".into())).child(prime_icon("discord",px(15.),rgb(0x6366f1))))
                    .child(detail(crate::l(locale, "在 Discord 状态中向好友展示您正在播放的音乐。", "Show what you're listening to on your Discord profile.").into())).child(small(discord_status_text(c, locale))))
                .child(BohrSwitch::new(format!("{}-b-discordRpcEnabled",self.id),c.discord_rpc_enabled).settings_style().size(BohrSwitchSize::Md).on_toggle(move|v,w,cx|if let Some(cb)=&on_discord{cb("discordRpcEnabled",v,w,cx)}))))
            .child(self.target("remote-control",div().px(px(16.)).py(px(14.)).flex().items_start().justify_between().gap(px(24.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(title(crate::l(locale, "局域网远程控制", "LAN Remote Control").into())).child(detail(crate::l(locale, "开启后，Android 可自动发现这台电脑。首次连接在电脑确认，之后直接重连。", "Allow Android devices on your LAN to discover this computer. Confirm the first pairing here; future sessions reconnect automatically.").into())))
                .child(BohrSwitch::new(format!("{}-remote-sw",self.id),c.remote_control_enabled).settings_style().size(BohrSwitchSize::Md).disabled(c.remote_busy).on_toggle(move|v,w,cx|if let Some(cb)=&on_remote{cb(ConnectionsSettingsCommand::ToggleRemoteControl(v),w,cx)}))));
        if c.remote_control_enabled {
            let on_manage=self.actions.on_toggle_bool.clone();
            body=body.child(div().px(px(16.)).py(px(14.)).flex().items_center().justify_between().gap(px(24.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                    .child(title(crate::l(locale,"允许远程管理插件","Allow remote plugin management").into()))
                    .child(detail(crate::l(locale,"已配对设备可通过加密连接上传、预览、安装、启停和卸载插件。","Paired devices can upload, review, install, enable, disable, and uninstall plugins over an encrypted connection.").into())))
                .child(BohrSwitch::new(format!("{}-remote-plugins-sw",self.id),c.remote_plugin_management).settings_style().size(BohrSwitchSize::Md)
                    .on_toggle(move|v,w,cx|if let Some(cb)=&on_manage{cb("remotePluginManagement",v,w,cx)})));
            let mut status = if c.remote_running {
                if locale.is_en() {
                    format!(
                        "Status: Running · Port {}",
                        c.remote_port
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "—".into())
                    )
                } else {
                    format!(
                        "状态：运行中 · 端口 {}",
                        c.remote_port
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "—".into())
                    )
                }
            } else {
                crate::l(locale, "状态：未运行", "Status: Not running").into()
            };
            if c.remote_paired {
                status.push_str(crate::l(locale, " · 已配对", " · Paired"))
            };
            if c.remote_client_count > 0 {
                if locale.is_en() {
                    status.push_str(&format!(" · {} client(s)", c.remote_client_count))
                } else {
                    status.push_str(&format!(" · {} 客户端", c.remote_client_count))
                }
            };
            let discovery = if c.remote_discovery_status == "advertising" {
                crate::l(
                    locale,
                    "手机可在同一局域网自动发现",
                    "Phones on the same LAN can discover automatically",
                )
                .into()
            } else if !c.remote_discovery_error.is_empty() {
                c.remote_discovery_error.clone()
            } else if c.remote_discovery_status.contains("回环") {
                c.remote_discovery_status.clone()
            } else {
                crate::l(locale, "局域网发现未启动", "LAN discovery not started").into()
            };
            let mut pairing = div()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(title(if c.remote_server_name.is_empty() {
                    crate::l(locale, "这台电脑", "This computer").into()
                } else {
                    c.remote_server_name.clone()
                }))
                .child(detail(status))
                .child(small(discovery));
            for r in &c.remote_pairing_requests {
                let mut text = if locale.is_en() {
                    format!("Pairing request · {}", r.address)
                } else {
                    format!("请求连接 · {}", r.address)
                };
                if !r.verification_code.is_empty() {
                    if locale.is_en() {
                        text.push_str(&format!(" · Code {}", r.verification_code))
                    } else {
                        text.push_str(&format!(" · 验证码 {}", r.verification_code))
                    }
                };
                pairing = pairing.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(12.))
                        .py(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(title(r.device_name.clone()))
                                .child(detail(text)),
                        )
                        .child(action_button(
                            format!("{}-rem-allow-{}", self.id, r.id),
                            crate::l(locale, "允许连接", "Allow").into(),
                            c.remote_busy,
                            false,
                            pal,
                            emit(ConnectionsSettingsCommand::DecideRemotePairing {
                                request_id: r.id.clone(),
                                allow: true,
                            }),
                        ))
                        .child(action_button(
                            format!("{}-rem-deny-{}", self.id, r.id),
                            crate::l(locale, "拒绝", "Deny").into(),
                            c.remote_busy,
                            false,
                            pal,
                            emit(ConnectionsSettingsCommand::DecideRemotePairing {
                                request_id: r.id.clone(),
                                allow: false,
                            }),
                        )),
                );
            }
            if !c.remote_trusted_devices.is_empty() {
                let mut devices = div()
                    .mt(px(16.))
                    .child(title(crate::l(locale, "已授权设备", "Authorized Devices").into()));
                for d in &c.remote_trusted_devices {
                    devices = devices.child(
                        div()
                            .py(px(12.))
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(12.))
                            .child(div().flex_1().min_w(px(160.)).child(detail(d.name.clone())))
                            .child(action_button(
                                format!("{}-rem-rev-{}", self.id, d.id),
                                crate::l(locale, "撤销授权", "Revoke").into(),
                                c.remote_busy,
                                false,
                                pal,
                                emit(ConnectionsSettingsCommand::RevokeRemoteDevice(d.id.clone())),
                            )),
                    );
                }
                pairing = pairing.child(devices);
            }
            let focus = window
                .use_keyed_state("remote-manual-focus", cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
                .tab_stop(true);
            crate::audit::record(
                "remote-manual-focused".into(),
                if focus.is_focused(window) {
                    vec![gpui::Bounds::new(
                        gpui::point(px(1.), px(1.)),
                        gpui::size(px(1.), px(1.)),
                    )]
                } else {
                    vec![]
                },
                cx,
            );
            let cb = callback.clone();
            let local = ui.clone();
            let toggle: RemoteAction = Rc::new(move |w, cx| {
                local.update(cx, |s, _| s.local_remote_manual_open = !manual_open);
                if let Some(cb) = &cb {
                    cb(
                        ConnectionsSettingsCommand::ToggleRemoteManual(!manual_open),
                        w,
                        cx,
                    )
                }
                w.refresh()
            });
            let mut manual = div().mt(px(16.)).text_color(ink).child(disclosure(
                format!("{}-rem-manual-tog", self.id),
                crate::l(locale, "浏览器遥控与手动连接", "Browser Remote & Manual Connect"),
                manual_open,
                focus,
                toggle,
                pal,
            ));
            if manual_open {
                if !c.remote_pin.is_empty() {
                    manual = manual.child(
                        div()
                            .mt(px(10.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .px(px(12.))
                                    .py(px(6.))
                                    .rounded(px(10.))
                                    .bg(pal.primary.opacity(0.12))
                                    .text_size(px(18.9))
                                    .line_height(px(22.))
                                    .font_family("NSimSun")
                                    .font_weight(FontWeight::BOLD)
                                    .flex()
                                    .children(
                                        c.remote_pin
                                            .chars()
                                            .map(|ch| div().pr(px(5.292)).child(ch.to_string())),
                                    ),
                            )
                            .child(action_button(
                                format!("{}-rem-rotate", self.id),
                                crate::l(
                                    locale,
                                    "更换 PIN 并撤销全部授权",
                                    "Rotate PIN & Revoke All",
                                )
                                .into(),
                                c.remote_busy,
                                false,
                                pal,
                                emit(ConnectionsSettingsCommand::RotateRemotePin),
                            ))
                            .child(action_button(
                                format!("{}-rem-refresh", self.id),
                                crate::l(locale, "刷新", "Refresh").into(),
                                c.remote_busy,
                                false,
                                pal,
                                emit(ConnectionsSettingsCommand::RefreshRemoteStatus),
                            )),
                    );
                }
                if !c.remote_qr_data_uri.is_empty() || !c.remote_urls.is_empty() {
                    let mut access = div()
                        .mt(px(12.))
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(16.));
                    if !c.remote_qr_data_uri.is_empty() {
                        access = access.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    img(resolve_image_source(&c.remote_qr_data_uri))
                                        .size(px(160.))
                                        .rounded(px(12.))
                                        .bg(rgb(0xffffff))
                                        .border_1()
                                        .border_color(rgba(0x11182714))
                                        .object_fit(ObjectFit::Contain),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(19.8))
                                        .text_color(rgb(0x6b7280))
                                        .child(crate::l(
                                            locale,
                                            "手机扫码打开遥控页",
                                            "Scan with phone to open remote control",
                                        )),
                                ),
                        );
                    }
                    let mut urls = div()
                        .mt(px(10.))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(6.));
                    for (i, url) in c.remote_urls.iter().enumerate() {
                        urls = urls.child(action_button(
                            format!("{}-rem-url-{i}", self.id),
                            url.clone(),
                            false,
                            true,
                            pal,
                            emit(ConnectionsSettingsCommand::CopyRemoteUrl(url.clone())),
                        ));
                    }
                    manual = manual.child(access.child(urls));
                }
            }
            pairing = pairing.child(manual);
            if !c.remote_error.is_empty() {
                pairing = pairing.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(12.))
                        .text_color(pal.danger)
                        .child(c.remote_error.clone()),
                );
            }
            if !c.remote_notice.is_empty() {
                pairing = pairing.child(small(c.remote_notice.clone()));
            }
            body = body.child(self.target("remote-pairing", pairing));
        }
        card = card.child(self.present("external-connections",body));
        card
    }
}
