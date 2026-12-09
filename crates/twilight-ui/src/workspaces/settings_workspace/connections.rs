#[path = "connections_remote.rs"]
mod remote;
use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::*;
use super::super::{
    WorkspacePalette, badge_pill, section_heading, workspace_card, workspace_palette,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSwitch,
    BohrSwitchSize, SelectOption,
};
use crate::icons::{prime_icon, resolve_image_source};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, StyledImage as _, Window, div, img, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use twilight_theme::ThemeIconSlot;

/// View-model driving [`BridgeOutputPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeOutputModel {
    pub manage: bool,
    pub supported: bool,
    pub hosting: bool,
    pub receiving: bool,
    pub selected_output_id: String,
    pub bridge_available: bool,
    pub bridge_connected: bool,
    pub bridge_name: String,
    pub group_id: Option<String>,
    pub invitation: String,
    pub peer_input: String,
    pub host_sample_rate_hz: u32,
    pub signal_chain_summary: String,
    pub error: String,
    pub notice: String,
    pub busy: bool,
    pub sample_rate_open: bool,
}

impl Default for BridgeOutputModel {
    fn default() -> Self {
        Self {
            manage: true,
            supported: true,
            hosting: false,
            receiving: false,
            selected_output_id: "local".into(),
            bridge_available: true,
            bridge_connected: false,
            bridge_name: "远程输出桥 (Bridge)".into(),
            group_id: None,
            invitation: String::new(),
            peer_input: String::new(),
            host_sample_rate_hz: 48_000,
            signal_chain_summary: "Core → 本机输出".into(),
            error: String::new(),
            notice: String::new(),
            busy: false,
            sample_rate_open: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct BridgeOutputActions {
    pub on_select_output: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_peer_input: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_connect_peer: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    pub on_set_host_sample_rate: Option<Rc<dyn Fn(u32, &mut Window, &mut App)>>,
    pub on_toggle_rate_open: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    pub on_toggle_host: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub on_copy_invitation: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
}

/// Core & Output Bridge control panel (`BridgeOutputPanel.vue`).
#[derive(IntoElement)]
pub struct BridgeOutputPanel {
    id: ElementId,
    model: BridgeOutputModel,
    actions: BridgeOutputActions,
    style: StyleRefinement,
}

impl BridgeOutputPanel {
    pub fn new(id: impl Into<ElementId>, model: BridgeOutputModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: BridgeOutputActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: BridgeOutputActions) -> Self {
        self.actions = actions;
        self
    }
}

impl Styled for BridgeOutputPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BridgeOutputPanel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = workspace_palette(cx);
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let state_label = if m.hosting {
            if m.receiving {
                crate::l(locale, "正在接收", "Receiving")
            } else {
                crate::l(locale, "等待 Core", "Waiting for Core")
            }
        } else if m.selected_output_id == "bridge" {
            if m.bridge_connected {
                crate::l(locale, "已连接", "Connected")
            } else {
                crate::l(locale, "连接中断", "Disconnected")
            }
        } else {
            crate::l(locale, "本机输出", "Local Output")
        };
        let live =
            (m.hosting && m.receiving) || (m.selected_output_id == "bridge" && m.bridge_connected);
        let bridge_display_name = if locale.is_en() && m.bridge_name == "远程输出桥 (Bridge)" {
            "Remote Output Bridge".to_string()
        } else {
            m.bridge_name.clone()
        };
        let chain_display = if locale.is_en() && m.signal_chain_summary == "Core → 本机输出" {
            "Core → Local Output"
        } else {
            m.signal_chain_summary.as_str()
        };

        let mut card = workspace_card(self.id.clone(), &pal).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    crate::l(locale, "Core 与输出桥", "Core & Output Bridge"),
                    if m.hosting {
                        crate::l(locale, "接收模式 · 本机 DSP 不叠加处理", "Receiver mode · Local DSP bypassed")
                    } else {
                        crate::l(locale, "主会话 · 选择声音的出口", "Primary session · Choose audio output destination")
                    },
                    &pal,
                ))
                .child(badge_pill(
                    state_label,
                    if live { pal.success } else { pal.fg_muted },
                    if live {
                        pal.success.opacity(0.16)
                    } else {
                        pal.hover_bg
                    },
                )),
        );

        if !m.supported {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.warning)
                    .child(crate::l(
                        locale,
                        "当前原生引擎不含输出桥；请重新构建或更新桌面端。",
                        "Current native engine does not include Output Bridge; rebuild or update the desktop app.",
                    )),
            );
        }

        if !m.hosting {
            let on_sel_local = self.actions.on_select_output.clone();
            let on_sel_bridge = self.actions.on_select_output.clone();
            let is_local = m.selected_output_id == "local";
            let is_bridge = m.selected_output_id == "bridge";
            card = card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new(
                            format!("{}-out-local", self.id),
                            crate::l(locale, "本机音频输出", "Local Audio Output"),
                        )
                            .variant(if is_local {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .icon(ThemeIconSlot::NavigationHome)
                            .disabled(m.busy || m.group_id.is_some())
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_sel_local {
                                    cb("local".into(), w, a);
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-out-bridge", self.id),
                            if !m.bridge_connected {
                                if locale.is_en() {
                                    format!("{bridge_display_name} · Reconnect")
                                } else {
                                    format!("{bridge_display_name} · 重新连接")
                                }
                            } else {
                                bridge_display_name.clone()
                            },
                        )
                        .variant(if is_bridge {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .icon(ThemeIconSlot::NavigationNetwork)
                        .disabled(m.busy || !m.bridge_available)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_sel_bridge {
                                cb("bridge".into(), w, a);
                            }
                        }),
                    ),
            );
        }

        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(if locale.is_en() {
                    format!("Signal chain: {chain_display}")
                } else {
                    format!("信号链: {chain_display}")
                }),
        );

        if m.manage && m.supported {
            if !m.hosting {
                let on_peer = self.actions.on_peer_input.clone();
                let on_conn = self.actions.on_connect_peer.clone();
                let peer_val = m.peer_input.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new(format!("{}-peer-in", self.id), m.peer_input.clone())
                                .placeholder("twilight-bridge://...")
                                .masked(true)
                                .disabled(m.busy)
                                .flex_1()
                                .on_change(move |v, w, a| {
                                    if let Some(cb) = &on_peer {
                                        cb(v, w, a);
                                    }
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-peer-conn", self.id),
                                crate::l(locale, "连接并选择", "Connect & Select"),
                            )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .disabled(m.busy || m.peer_input.trim().is_empty())
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_conn {
                                        cb(peer_val.clone(), w, a);
                                    }
                                }),
                        ),
                );
            }

            let rate_opts: Vec<SelectOption> = BRIDGE_HOST_SAMPLE_RATES
                .iter()
                .map(|&r| SelectOption::new(r.to_string(), format!("{:.1} kHz", r as f64 / 1000.0)))
                .collect();
            let on_tog_rate = self.actions.on_toggle_rate_open.clone();
            let on_sel_rate = self.actions.on_set_host_sample_rate.clone();
            let on_tog_host = self.actions.on_toggle_host.clone();
            let on_copy = self.actions.on_copy_invitation.clone();
            let inv_copy = m.invitation.clone();

            let mut host_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.fg)
                        .child(crate::l(
                            locale,
                            "允许此电脑作为输出桥接收端",
                            "Allow this computer as an Output Bridge receiver",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            BohrSelect::new(
                                format!("{}-host-rate", self.id),
                                m.host_sample_rate_hz.to_string(),
                                rate_opts,
                            )
                            .open(m.sample_rate_open)
                            .disabled(m.busy || m.hosting)
                            .w(px(110.0))
                            .on_toggle(move |o, w, a| {
                                if let Some(cb) = &on_tog_rate {
                                    cb(o, w, a);
                                }
                            })
                            .on_select(move |val, w, a| {
                                if let (Ok(rate), Some(cb)) = (val.parse::<u32>(), &on_sel_rate) {
                                    cb(rate, w, a);
                                }
                            }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-host-btn", self.id),
                                if m.hosting {
                                    crate::l(locale, "关闭并撤销", "Stop & Revoke")
                                } else {
                                    crate::l(locale, "开启接收", "Start Receiving")
                                },
                            )
                            .variant(if m.hosting {
                                BohrButtonVariant::Danger
                            } else {
                                BohrButtonVariant::Primary
                            })
                            .size(BohrButtonSize::Sm)
                            .disabled(m.busy || m.selected_output_id == "bridge")
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_tog_host {
                                    cb(w, a);
                                }
                            }),
                        ),
                );
            if m.hosting && !m.invitation.is_empty() {
                host_row = host_row.child(
                    BohrButton::new(
                        format!("{}-copy-inv", self.id),
                        crate::l(locale, "复制邀请令牌", "Copy Invite Token"),
                    )
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_copy {
                                cb(inv_copy.clone(), w, a);
                            }
                        }),
                );
            }
            card = card.child(host_row);
        }

        if !m.error.is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.danger)
                    .child(m.error.clone()),
            );
        } else if !m.notice.is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.success)
                    .child(m.notice.clone()),
            );
        }

        let mut root = div();
        *root.style() = self.style;
        root.child(card)
    }
}

#[derive(Default)]
struct ConnectionsUiState {
    local_ext_open: bool,
    local_proxy_open: bool,
    local_remote_manual_open: bool,
    local_proxy_menu_open: bool,
}

fn discord_status_text(c: &ConnectionsSettingsModel, locale: crate::UiLocale) -> String {
    if !c.discord_rpc_enabled {
        return crate::l(locale, "已关闭", "Off").into();
    }
    if c.discord_connected {
        return crate::l(locale, "已连接", "Connected").into();
    }
    if !c.discord_error.is_empty() {
        return if locale.is_en() {
            format!("Disconnected: {}", c.discord_error)
        } else {
            format!("未连接：{}", c.discord_error)
        };
    }
    crate::l(locale, "未连接（等待 Discord）", "Disconnected (waiting for Discord)").into()
}

fn ncm_sync_status_text(c: &ConnectionsSettingsModel, locale: crate::UiLocale) -> String {
    if !c.ncm_sync_error.is_empty() {
        return c.ncm_sync_error.clone();
    }
    if !c.ncm_sync_loaded {
        return crate::l(locale, "正在读取同步状态…", "Loading sync status…").into();
    }
    if !c.ncm_sync_available {
        return crate::l(
            locale,
            "网易云音源未启用，或此设备暂不支持听歌同步。",
            "NetEase Music source is disabled or listening sync is unsupported on this device.",
        )
        .into();
    }
    if !c.ncm_sync_enabled {
        return crate::l(locale, "已关闭", "Off").into();
    }
    if c.ncm_sync_pending > 0 {
        return if locale.is_en() {
            format!("Submitting {} listening record(s)…", c.ncm_sync_pending)
        } else {
            format!("正在提交 {} 条听歌记录…", c.ncm_sync_pending)
        };
    }
    if !c.ncm_sync_last_title.is_empty() {
        return if locale.is_en() {
            format!(
                "Last submitted: {} · {} s",
                c.ncm_sync_last_title, c.ncm_sync_last_seconds
            )
        } else {
            format!(
                "最近已提交：{} · {} 秒",
                c.ncm_sync_last_title, c.ncm_sync_last_seconds
            )
        };
    }
    crate::l(
        locale,
        "已开启，登录后播放的歌曲会在切歌或结束时提交。",
        "Enabled; tracks played after sign-in are submitted on track change or end.",
    )
    .into()
}

impl SettingsPageView {
    pub(super) fn render_connections(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let c = &m.connections;
        let dark = sc.dark;
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let border_c =
            Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let control_shadow = vec![gpui::BoxShadow {
            color: Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let ui_state =
            window.use_keyed_state("settings-connections-ui", cx, |_, _| ConnectionsUiState::default());
        let ui_snap = ui_state.read(cx);
        let has_cb = self.actions.on_connections.is_some();
        let ext_anchor_open = matches!(
            m.active_anchor.as_deref(),
            Some("external-connections" | "discord" | "remote-control" | "remote-pairing")
        );
        let proxy_anchor_open = matches!(
            m.active_anchor.as_deref(),
            Some("network-proxy" | "proxy-mode" | "proxy-host" | "proxy-port" | "proxy-fallback")
        );
        let ext_open = if has_cb {
            c.external_connections_open || ext_anchor_open
        } else {
            c.external_connections_open || ui_snap.local_ext_open || ext_anchor_open
        };
        let proxy_open = if has_cb {
            c.network_proxy_open || proxy_anchor_open
        } else {
            c.network_proxy_open || ui_snap.local_proxy_open || proxy_anchor_open
        };
        let manual_open = if has_cb {
            c.remote_manual_open || ui_snap.local_remote_manual_open
        } else {
            ui_snap.local_remote_manual_open
        };
        let proxy_menu_open = if has_cb {
            c.proxy_mode_menu_open
        } else {
            ui_snap.local_proxy_menu_open
        };

        let on_conn = self.actions.on_connections.clone();
        let on_bool = self.actions.on_toggle_bool.clone();

        let setting_row = |title: &'static str,
                           desc: &'static str,
                           substatus: Option<(String, bool)>,
                           right: AnyElement,
                           has_border: bool| {
            div()
                .w_full()
                .py(px(12.0))
                .when(has_border, |d| d.border_b_1().border_color(border_c))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(20.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(18.5))
                                .text_color(muted)
                                .child(desc),
                        )
                        .when_some(substatus, |d, (text, is_err)| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(if is_err {
                                        pal.danger
                                    } else {
                                        Hsla::from(muted)
                                    })
                                    .child(text),
                            )
                        }),
                )
                .child(div().flex_shrink_0().child(right))
        };

        // 1. 播放控制 (SMTC + Taskbar Thumbar)
        let playback_card = div()
            .w_full()
            .p(px(22.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow.clone())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .mb(px(4.0))
                    .child(crate::l(locale, "播放控制", "Playback Controls")),
            )
            .child(self.target(
                "system-media",
                div()
                    .w_full()
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(border_c)
                    .child(self.bool_toggle(
                        pal,
                        "smtcEnabled",
                        crate::l(locale, "原生媒体控制 (SMTC)", "System Media Controls (SMTC)"),
                        crate::l(
                            locale,
                            "响应键盘多媒体按键，在系统媒体面板及 FluentFlyout 等兼容工具中显示歌曲、封面和播放控制。",
                            "Responds to media keys and displays track info, artwork, and playback controls in the OS media overlay and compatible tools like FluentFlyout.",
                        ),
                        m.smtc_enabled,
                    )),
            ))
            .child(self.target(
                "taskbar-controls",
                div().w_full().pt(px(4.0)).child(self.bool_toggle(
                    pal,
                    "taskbarThumbarButtonsEnabled",
                    crate::l(locale, "任务栏缩略图按钮", "Taskbar Thumbnail Controls"),
                    crate::l(
                        locale,
                        "悬停在 Windows 任务栏图标上，即可切歌、播放/暂停和喜欢歌曲。",
                        "Hover over the Windows taskbar icon to skip, play/pause, or favorite tracks.",
                    ),
                    c.taskbar_thumbar_buttons_enabled,
                )),
            ));

        // 2. 账号状态 & 听歌记录
        let on_ncm_sync = on_bool.clone();
        let ncm_disabled = !c.ncm_sync_available && !c.ncm_sync_enabled;
        let account_card = div()
            .w_full()
            .p(px(22.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow.clone())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .mb(px(4.0))
                    .child(crate::l(
                        locale,
                        "账号状态与听歌记录",
                        "Account Status & Scrobbling",
                    )),
            )
            .child(self.target(
                "check-login",
                div()
                    .w_full()
                    .pb(px(10.0))
                    .border_b_1()
                    .border_color(border_c)
                    .child(self.bool_toggle(
                        pal,
                        "autoCheckLogin",
                        crate::l(
                            locale,
                            "启动时检查网易云登录",
                            "Check NetEase Login at Startup",
                        ),
                        crate::l(
                            locale,
                            "应用启动后自动刷新内置网易云音源的登录状态。",
                            "Automatically refreshes the built-in NetEase Music source login status on startup.",
                        ),
                        c.auto_check_login,
                    )),
            ))
            .child(self.target(
                "ncm-listening-sync",
                setting_row(
                    crate::l(
                        locale,
                        "同步听歌记录到网易云",
                        "Sync Listening History to NetEase",
                    ),
                    crate::l(
                        locale,
                        "将开启后实际收听的歌曲和时长同步至当前网易云账号。本地歌曲需已关联网易云歌曲。",
                        "Syncs tracks and listening duration played while enabled to your NetEase account. Local tracks must be matched to NetEase tracks.",
                    ),
                    Some((ncm_sync_status_text(c, locale), !c.ncm_sync_error.is_empty())),
                    BohrSwitch::new(format!("{}-ncm-sync", self.id), c.ncm_sync_enabled)
                        .settings_style()
                        .size(BohrSwitchSize::Md)
                        .disabled(ncm_disabled)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &on_ncm_sync {
                                cb("ncmListeningSyncEnabled", v, w, a);
                            }
                        })
                        .into_any_element(),
                    false,
                ),
            ));

        let ext_card = self.remote_connections_panel(pal, ext_open, manual_open, ui_state.clone(), window, cx);

        // 4. 网络代理 (`network-proxy`: proxyMode, proxyHost, proxyPort, proxyAllowDirectFallback)
        let proxy_summary = match c.proxy_mode.as_str() {
            "custom" => crate::l(locale, "自定义代理", "Custom Proxy"),
            "off" => crate::l(locale, "已关闭", "Off"),
            _ => crate::l(locale, "自动检测", "Auto-detect"),
        };
        let next_proxy = !proxy_open;
        let ui_proxy = ui_state.clone();
        let on_proxy_tog = on_conn.clone();
        let mut proxy_card = div()
            .w_full()
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow)
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-proxy-disc",
                        self.id
                    ))))
                    .w_full()
                    .px(px(22.0))
                    .py(px(16.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .on_click(move |_, w, a| {
                        ui_proxy.update(a, |s, _| s.local_proxy_open = next_proxy);
                        if let Some(cb) = &on_proxy_tog {
                            cb(ConnectionsSettingsCommand::ToggleNetworkProxy(next_proxy), w, a);
                        }
                        w.refresh();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "网络代理", "Network Proxy")),
                            )
                            .child(
                                div().text_size(px(12.0)).text_color(muted).child(proxy_summary),
                            ),
                    )
                    .child(prime_icon(
                        if proxy_open { "chevron-up" } else { "chevron-down" },
                        px(14.0),
                        muted,
                    )),
            );

        if proxy_open {
            let proxy_opts = vec![
                SelectOption::new("auto", crate::l(locale, "自动检测", "Auto-detect")),
                SelectOption::new("custom", crate::l(locale, "自定义", "Custom")),
                SelectOption::new("off", crate::l(locale, "关闭", "Off")),
            ];
            let ui_pm_tog = ui_state.clone();
            let ui_pm_sel = ui_state.clone();
            let on_pm_tog = on_conn.clone();
            let on_pm_sel = on_conn.clone();
            let on_host = on_conn.clone();
            let on_port = on_conn.clone();
            let on_fb = on_bool.clone();
            let mode = c.proxy_mode.as_str();
            let show_custom = mode == "custom";
            let show_fallback = mode != "off";

            let mut proxy_body = div()
                .w_full()
                .px(px(22.0))
                .pb(px(18.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(border_c)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .mb(px(4.0))
                        .child(crate::l(
                            locale,
                            "音源连接需要代理时展开；代理更改需要重启应用后生效。",
                            "Expand if music sources need a proxy; proxy changes require restarting the app.",
                        )),
                )
                .child(self.target(
                    "proxy-mode",
                    setting_row(
                        crate::l(locale, "代理模式", "Proxy Mode"),
                        crate::l(
                            locale,
                            "为流媒体插件（YouTube Music 等）配置 HTTP 代理，需重启后生效。",
                            "Configure an HTTP proxy for streaming plugins (such as YouTube Music); requires restart.",
                        ),
                        None,
                        BohrSelect::new(
                            format!("{}-proxy-mode", self.id),
                            if matches!(mode, "custom" | "off") {
                                mode.to_string()
                            } else {
                                "auto".into()
                            },
                            proxy_opts,
                        )
                        .open(proxy_menu_open)
                        .w(px(176.0))
                        .on_toggle(move |open, w, a| {
                            ui_pm_tog.update(a, |s, _| s.local_proxy_menu_open = open);
                            if let Some(cb) = &on_pm_tog {
                                cb(ConnectionsSettingsCommand::ProxyModeMenu(open), w, a);
                            }
                            w.refresh();
                        })
                        .on_select(move |val, w, a| {
                            ui_pm_sel.update(a, |s, _| s.local_proxy_menu_open = false);
                            if let Some(cb) = &on_pm_sel {
                                cb(ConnectionsSettingsCommand::SetProxyMode(val.to_string()), w, a);
                            }
                            w.refresh();
                        })
                        .into_any_element(),
                        show_custom || show_fallback,
                    ),
                ));

            if show_custom {
                let port_text = if c.proxy_port == 0 {
                    String::new()
                } else {
                    c.proxy_port.to_string()
                };
                proxy_body = proxy_body
                    .child(self.target(
                        "proxy-host",
                        setting_row(
                            crate::l(locale, "代理地址", "Proxy Host"),
                            crate::l(
                                locale,
                                "HTTP 代理服务器地址，不含协议前缀。",
                                "HTTP proxy server hostname or IP without scheme.",
                            ),
                            None,
                            BohrInput::new(
                                format!("{}-proxy-host-{}", self.id, c.proxy_input_revision),
                                c.proxy_host.clone(),
                            )
                            .placeholder("127.0.0.1")
                            .max_length(255)
                            .commit_on_blur()
                            .w(px(210.0))
                            .on_submit(move |val, w, a| {
                                if let Some(cb) = &on_host {
                                    cb(ConnectionsSettingsCommand::SetProxyHost(val.to_string()), w, a);
                                }
                            })
                            .into_any_element(),
                            true,
                        ),
                    ))
                    .child(self.target(
                        "proxy-port",
                        setting_row(
                            crate::l(locale, "代理端口", "Proxy Port"),
                            crate::l(locale, "HTTP 代理服务器端口。", "HTTP proxy server port."),
                            None,
                            BohrInput::new(
                                format!("{}-proxy-port-{}", self.id, c.proxy_input_revision),
                                port_text,
                            )
                            .placeholder("7897")
                            .max_length(5)
                            .commit_on_blur()
                            .w(px(140.0))
                            .on_submit(move |val, w, a| {
                                if let Some(cb) = &on_port {
                                    cb(ConnectionsSettingsCommand::SetProxyPort(val.to_string()), w, a);
                                }
                            })
                            .into_any_element(),
                            show_fallback,
                        ),
                    ));
            }
            if show_fallback {
                proxy_body = proxy_body.child(self.target(
                    "proxy-fallback",
                    setting_row(
                        crate::l(
                            locale,
                            "代理失败时允许直连",
                            "Allow Direct Connection on Proxy Failure",
                        ),
                        crate::l(
                            locale,
                            "默认关闭。开启后代理连接失败才会尝试直连；已取消的请求永不回退。",
                            "Off by default. When enabled, falls back to direct connection on proxy errors; cancelled requests never fall back.",
                        ),
                        None,
                        BohrSwitch::new(
                            format!("{}-proxy-fb-sw", self.id),
                            c.proxy_allow_direct_fallback,
                        )
                        .settings_style()
                        .size(BohrSwitchSize::Md)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &on_fb {
                                cb("proxyAllowDirectFallback", v, w, a);
                            }
                        })
                        .into_any_element(),
                        false,
                    ),
                ));
            }
            proxy_card = proxy_card.child(self.present("network-proxy",proxy_body));
        }else{proxy_card=proxy_card.child(self.disclosure("network-proxy",None));}

        pane = pane
            .child(playback_card)
            .child(account_card)
            .child(
                BridgeOutputPanel::new(
                    format!("{}-conn-bridge", self.id),
                    m.bridge.clone(),
                )
                .actions(self.actions.bridge.clone()),
            )
            .child(div().p(px(24.)).rounded(px(20.)).bg(card_bg).flex().flex_col().gap(px(24.))
                .child(self.target("external-connections",ext_card))
                .child(self.disclosure_flow.wrap("network-proxy-group",proxy_card)));
        pane
    }
}
