use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LoginMethod {
    #[default]
    QrCode,
    PhoneCaptcha,
    Password,
    Cookie,
    Server,
}

impl LoginMethod {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::QrCode, UiLocale::EnUs) => "QR Code",
            (Self::QrCode, UiLocale::ZhCn) => "扫码登录",
            (Self::PhoneCaptcha, UiLocale::EnUs) => "SMS Code",
            (Self::PhoneCaptcha, UiLocale::ZhCn) => "手机验证码",
            (Self::Password, UiLocale::EnUs) => "Password",
            (Self::Password, UiLocale::ZhCn) => "账号密码",
            (Self::Cookie, UiLocale::EnUs) => "Cookie Import",
            (Self::Cookie, UiLocale::ZhCn) => "Cookie 导入",
            (Self::Server, UiLocale::EnUs) => "Server Auth",
            (Self::Server, UiLocale::ZhCn) => "服务器认证",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum QrLoginStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Scanned,
    Expired,
    Success,
    Error,
}

impl QrLoginStatus {
    /// Maps NetEase QR polling response codes (`800/801/802/803`) to UI states.
    pub const fn from_ncm_code(code: i32) -> Self {
        match code {
            800 => Self::Expired,
            801 => Self::Ready,
            802 => Self::Scanned,
            803 => Self::Success,
            _ => Self::Error,
        }
    }

    pub const fn status_text(self) -> &'static str {
        self.status_text_for(UiLocale::ZhCn)
    }

    pub const fn status_text_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Idle, UiLocale::EnUs) => "Click to generate QR code",
            (Self::Idle, UiLocale::ZhCn) => "点击生成二维码",
            (Self::Loading, UiLocale::EnUs) => "Generating QR code…",
            (Self::Loading, UiLocale::ZhCn) => "正在生成二维码…",
            (Self::Ready, UiLocale::EnUs) => "Waiting for scan (801) · Scan with the mobile app",
            (Self::Ready, UiLocale::ZhCn) => "等待扫码 (801) · 打开手机端 App 扫描",
            (Self::Scanned, UiLocale::EnUs) => "Scanned (802) · Confirm on your phone",
            (Self::Scanned, UiLocale::ZhCn) => "已扫码待确认 (802) · 请在手机上点击授权",
            (Self::Expired, UiLocale::EnUs) => "QR code expired (800) · Click refresh",
            (Self::Expired, UiLocale::ZhCn) => "二维码已过期 (800) · 点击刷新",
            (Self::Success, UiLocale::EnUs) => "Login authorized (803)",
            (Self::Success, UiLocale::ZhCn) => "授权登录成功 (803)",
            (Self::Error, UiLocale::EnUs) => "QR status error · Please retry",
            (Self::Error, UiLocale::ZhCn) => "二维码状态异常 · 请重试",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginProviderCardModel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub available: bool,
    pub logged_in: bool,
    pub user_nickname: Option<String>,
    pub user_id: Option<String>,
    pub avatar_url: Option<String>,
    pub supports_qr: bool,
    pub supports_phone_captcha: bool,
    pub supports_password: bool,
    pub supports_cookie: bool,
    pub supports_server: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginPageModel {
    pub providers: Vec<LoginProviderCardModel>,
    pub selected_provider_id: Option<String>,
    pub active_method: LoginMethod,
    pub qr_status: QrLoginStatus,
    pub qr_image_data_uri: Option<String>,
    pub qr_key: Option<String>,
    pub phone: String,
    pub country_code: String,
    pub captcha_code: String,
    pub captcha_cooldown_sec: u32,
    pub account_identifier: String,
    pub password_input: String,
    pub cookie_input: String,
    pub server_url: String,
    pub server_username: String,
    pub server_password: String,
    pub disclaimer_accepted: bool,
    pub uid_copied: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub status_message: Option<String>,
}

impl Default for LoginPageModel {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            selected_provider_id: None,
            active_method: LoginMethod::QrCode,
            qr_status: QrLoginStatus::Idle,
            qr_image_data_uri: None,
            qr_key: None,
            phone: String::new(),
            country_code: "86".to_string(),
            captcha_code: String::new(),
            captcha_cooldown_sec: 0,
            account_identifier: String::new(),
            password_input: String::new(),
            cookie_input: String::new(),
            server_url: String::new(),
            server_username: String::new(),
            server_password: String::new(),
            disclaimer_accepted: true,
            uid_copied: false,
            busy: false,
            error: None,
            status_message: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginAction {
    SelectProvider(String),
    BackToProviders,
    SelectMethod(LoginMethod),
    AcceptDisclaimer,
    RefreshQr,
    PollQrStatus,
    UpdatePhone(String),
    UpdateCountryCode(String),
    UpdateCaptcha(String),
    SendPhoneCaptcha,
    SubmitPhoneCaptcha,
    UpdateIdentifier(String),
    UpdatePassword(String),
    SubmitPasswordLogin,
    UpdateCookie(String),
    SubmitCookieImport,
    UpdateServerUrl(String),
    UpdateServerUsername(String),
    UpdateServerPassword(String),
    SubmitServerLogin,
    CopyUid(String),
    Logout(String),
    ContinueAfterSuccess,
}

pub type LoginActions = ActionBus<LoginAction>;

#[derive(Clone, IntoElement)]
pub struct LoginPageView {
    pub model: LoginPageModel,
    pub actions: LoginActions,
}

impl LoginPageView {
    pub fn new(model: LoginPageModel, actions: LoginActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for LoginPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        let active_provider = self
            .model
            .selected_provider_id
            .as_ref()
            .and_then(|id| self.model.providers.iter().find(|p| &p.id == id));

        if let Some(prov) = active_provider {
            if !prov.logged_in && !self.model.disclaimer_accepted {
                let bus_acc = self.actions.clone();
                let bus_can = self.actions.clone();
                return div()
                    .size_full()
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(rgb(0x0d121d), 0.0),
                        linear_color_stop(rgb(0x10141c), 1.0),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(480.0))
                            .p(px(28.0))
                            .rounded(px(22.0))
                            .bg(rgb(0x181a1f))
                            .border_1()
                            .border_color(rgba(0xffffff18))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(pal.fg_muted)
                                    .child(if locale.is_en() {
                                        format!("Sign in to {}", prov.name)
                                    } else {
                                        "登录 NetEase Cloud Music".to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xf8fafc))
                                    .child(l(locale, "免责声明", "Disclaimer")),
                            )
                            .child(
                                div()
                                    .mt(px(4.0))
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "Twilight Echo 提供插件接入能力，音源服务与内容由对应平台提供。",
                                        "Twilight Echo provides plugin integration only; audio services and content are provided by the respective platforms.",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "使用插件须遵守对应平台的服务条款，仅访问你有权使用的内容。登录不会授予额外的会员或版权权限。",
                                        "Using plugins must comply with the platform's Terms of Service. Sign-in does not grant additional membership or licensing rights.",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "第三方接口可能变更或限制访问。请自行判断并承担账号授权及使用插件的相关风险。",
                                        "Third-party APIs may change or restrict access. You assume responsibility for authorizing accounts and using plugins.",
                                    )),
                            )
                            .child(
                                div()
                                    .mt(px(10.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("login-disclaimer-cancel")
                                            .px(px(20.0))
                                            .py(px(10.0))
                                            .rounded(px(12.0))
                                            .bg(rgba(0xffffff08))
                                            .border_1()
                                            .border_color(rgb(0x3b82f6))
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(0xf8fafc))
                                            .cursor_pointer()
                                            .on_click(move |_, _, _| {
                                                bus_can.emit(&LoginAction::BackToProviders)
                                            })
                                            .child(l(locale, "取消", "Cancel")),
                                    )
                                    .child(
                                        div()
                                            .id("login-accept-disclaimer")
                                            .px(px(22.0))
                                            .py(px(10.0))
                                            .rounded(px(12.0))
                                            .bg(rgb(0x2563eb))
                                            .hover(|s| s.bg(rgb(0x3b82f6)))
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0xffffff))
                                            .cursor_pointer()
                                            .on_click(move |_, _, _| {
                                                bus_acc.emit(&LoginAction::AcceptDisclaimer)
                                            })
                                            .child(l(locale, "同意并继续", "Agree & Continue")),
                                    ),
                            ),
                    )
                    .into_any_element();
            }
        }

        let header = hub_header(
            "ACCOUNT CENTER",
            active_provider
                .map(|p| {
                    if locale.is_en() {
                        format!("Connect {}", p.name)
                    } else {
                        format!("连接 {}", p.name)
                    }
                })
                .unwrap_or_else(|| {
                    l(locale, "选择音乐平台账号", "Choose Music Platform Account").to_string()
                }),
            Some(
                l(
                    locale,
                    "凭据仅保留在本机 DPAPI / AES-256-GCM 加密存储中，不上传外部服务器",
                    "Credentials are stored locally using DPAPI / AES-256-GCM encryption and never uploaded",
                )
                .into(),
            ),
            active_provider.map(|_| {
                let bus = self.actions.clone();
                BohrButton::new("login-back-list", l(locale, "全部平台", "All Platforms"))
                    .size(BohrButtonSize::Sm)
                    .icon(ThemeIconSlot::NavigationBack)
                    .on_click(move |_, _, _| bus.emit(&LoginAction::BackToProviders))
                    .into_any_element()
            }),
            &pal,
        );

        let content: AnyElement = if let Some(prov) = active_provider {
            if prov.logged_in {
                let pid_out = prov.id.clone();
                let uid_str = prov.user_id.clone().unwrap_or_default();
                let bus_out = self.actions.clone();
                let bus_copy = self.actions.clone();
                let bus_cont = self.actions.clone();
                hub_card(&pal)
                    .max_w(px(560.0))
                    .mx_auto()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .child(CoverImg::new(prov.avatar_url.clone(), px(76.0), px(999.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(20.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(pal.fg)
                                                    .child(
                                                        prov.user_nickname
                                                            .clone()
                                                            .unwrap_or_else(|| prov.name.clone()),
                                                    ),
                                            )
                                            .child(hub_badge(
                                                l(locale, "已连接", "Connected"),
                                                HubBadgeTone::Success,
                                                &pal,
                                            )),
                                    )
                                    .when(!uid_str.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(format!("UID: {uid_str}")),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                BohrButton::new(
                                    "login-continue",
                                    l(locale, "进入在线音乐库", "Open Streaming Library"),
                                )
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        bus_cont.emit(&LoginAction::ContinueAfterSuccess);
                                    }),
                            )
                            .when(!uid_str.is_empty(), |this| {
                                let u_cp = uid_str.clone();
                                this.child(
                                    BohrButton::new(
                                        "login-copy-uid",
                                        if self.model.uid_copied {
                                            l(locale, "已复制 UID", "UID Copied")
                                        } else {
                                            l(locale, "复制 UID", "Copy UID")
                                        },
                                    )
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(
                                        move |_, _, _| {
                                            bus_copy.emit(&LoginAction::CopyUid(u_cp.clone()));
                                        },
                                    ),
                                )
                            })
                            .child(
                                BohrButton::new("login-logout", l(locale, "退出登录", "Log Out"))
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        bus_out.emit(&LoginAction::Logout(pid_out.clone()));
                                    }),
                            ),
                    )
                    .into_any_element()
            } else if !self.model.disclaimer_accepted {
                let bus = self.actions.clone();
                hub_card(&pal)
                    .max_w(px(560.0))
                    .mx_auto()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(l(
                                locale,
                                "第三方平台账号免责声明",
                                "Third-Party Account Disclaimer",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(l(
                                locale,
                                "登录过程仅与官方音源接口通信，所有会话 Cookie 使用本机加密存储，请勿向他人泄露凭据或 QR 授权凭证。",
                                "Login communicates only with official provider APIs. Session cookies are stored locally encrypted—never share credentials or QR tokens.",
                            )),
                    )
                    .child(
                        BohrButton::new(
                            "login-accept-disclaimer",
                            l(locale, "已知晓并继续登录", "Acknowledge & Continue"),
                        )
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_, _, _| bus.emit(&LoginAction::AcceptDisclaimer)),
                    )
                    .into_any_element()
            } else {
                render_login_method_stage(prov, &self.model, &self.actions, locale, window, cx, &pal)
            }
        } else if self.model.providers.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(locale, "暂无支持登录的音源插件", "No Login-Capable Source Plugins"),
                l(
                    locale,
                    "请在“扩展中心”启用网易云音乐或其它在线音源插件",
                    "Enable NetEase Cloud Music or another online source plugin in Extensions",
                ),
                None,
                &pal,
            )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(self.model.providers.iter().enumerate().map(|(i, card)| {
                    let pid = card.id.clone();
                    let bus = self.actions.clone();
                    hub_card(&pal)
                        .id(ElementId::Name(SharedString::from(format!(
                            "login-card-{i}-{}",
                            card.id
                        ))))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover_bg))
                        .on_click(move |_, _, _| {
                            bus.emit(&LoginAction::SelectProvider(pid.clone()))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(CoverImg::new(
                                            card.avatar_url.clone(),
                                            px(48.0),
                                            px(12.0),
                                        ))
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
                                                                .text_size(px(15.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(pal.fg)
                                                                .child(card.name.clone()),
                                                        )
                                                        .child(hub_badge(
                                                            if card.logged_in {
                                                                l(locale, "已连接", "Connected")
                                                            } else if card.available {
                                                                l(locale, "可登录", "Available")
                                                            } else {
                                                                l(locale, "不可用", "Unavailable")
                                                            },
                                                            if card.logged_in {
                                                                HubBadgeTone::Success
                                                            } else if card.available {
                                                                HubBadgeTone::Accent
                                                            } else {
                                                                HubBadgeTone::Warning
                                                            },
                                                            &pal,
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(pal.fg_muted)
                                                        .child(
                                                            card.user_nickname
                                                                .clone()
                                                                .unwrap_or_else(|| {
                                                                    card.description.clone()
                                                                }),
                                                        ),
                                                ),
                                        ),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("login-open-{i}"),
                                        if card.logged_in {
                                            l(locale, "管理", "Manage")
                                        } else {
                                            l(locale, "登录", "Sign In")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft),
                                ),
                        )
                }))
                .into_any_element()
        };

        scrollable_page_frame(
            "login-page-scroll",
            window,
            cx,
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(header)
                .when_some(self.model.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, &pal))
                })
                .when_some(self.model.status_message.clone(), |this, msg| {
                    this.child(hub_banner(msg, false, &pal))
                })
                .child(content),
        )
    }
}

fn render_login_method_stage(
    prov: &LoginProviderCardModel,
    model: &LoginPageModel,
    actions: &LoginActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let mut supported = Vec::new();
    if prov.supports_qr {
        supported.push(LoginMethod::QrCode);
    }
    if prov.supports_phone_captcha {
        supported.push(LoginMethod::PhoneCaptcha);
    }
    if prov.supports_password {
        supported.push(LoginMethod::Password);
    }
    if prov.supports_cookie {
        supported.push(LoginMethod::Cookie);
    }
    if prov.supports_server {
        supported.push(LoginMethod::Server);
    }
    if supported.is_empty() {
        supported.push(LoginMethod::QrCode);
    }

    let tabs =
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(supported.into_iter().enumerate().map(|(i, method)| {
                let active = model.active_method == method;
                let bus = actions.clone();
                BohrButton::new(format!("login-meth-{i}"), method.label_for(locale))
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_, _, _| bus.emit(&LoginAction::SelectMethod(method)))
            }));

    let form_body: AnyElement = match model.active_method {
        LoginMethod::QrCode => {
            let bus_ref = actions.clone();
            let bus_poll = actions.clone();
            let qr_box = render_qr_preview_box(
                "login-qr-code-box",
                model.qr_image_data_uri.as_deref(),
                model.qr_key.as_deref().unwrap_or("twilight-echo-qr"),
                192.0,
                pal,
            );
            let tone = match model.qr_status {
                QrLoginStatus::Success => HubBadgeTone::Success,
                QrLoginStatus::Scanned => HubBadgeTone::Info,
                QrLoginStatus::Expired | QrLoginStatus::Error => HubBadgeTone::Danger,
                _ => HubBadgeTone::Accent,
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(12.0))
                .child(qr_box)
                .child(hub_badge(
                    model.qr_status.status_text_for(locale),
                    tone,
                    pal,
                ))
                .when_some(model.qr_key.clone(), |this, k| {
                    this.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.fg_muted)
                            .child(format!("Key: {k}")),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            BohrButton::new(
                                "login-qr-refresh",
                                l(locale, "刷新二维码", "Refresh QR Code"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .icon(ThemeIconSlot::NavigationRefresh)
                                .on_click(move |_, _, _| bus_ref.emit(&LoginAction::RefreshQr)),
                        )
                        .child(
                            BohrButton::new(
                                "login-qr-poll",
                                l(locale, "检查扫码状态", "Check Scan Status"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .on_click(move |_, _, _| bus_poll.emit(&LoginAction::PollQrStatus)),
                        ),
                )
                .into_any_element()
        }
        LoginMethod::PhoneCaptcha => {
            let f_cc = make_focus_handle("login-cc", window, cx);
            let f_ph = make_focus_handle("login-phone", window, cx);
            let f_cap = make_focus_handle("login-captcha", window, cx);
            let b_cc = actions.clone();
            let b_ph = actions.clone();
            let b_cap = actions.clone();
            let b_send = actions.clone();
            let b_sub = actions.clone();
            let cooldown = model.captcha_cooldown_sec;
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("login-country-code", model.country_code.clone())
                                .placeholder("86")
                                .track_focus(f_cc)
                                .on_change(move |v, win, _| {
                                    b_cc.emit(&LoginAction::UpdateCountryCode(v));
                                    win.refresh();
                                })
                                .w(px(82.0)),
                        )
                        .child(
                            BohrInput::new("login-phone-input", model.phone.clone())
                                .placeholder(l(locale, "输入手机号码", "Enter phone number"))
                                .track_focus(f_ph)
                                .on_change(move |v, win, _| {
                                    b_ph.emit(&LoginAction::UpdatePhone(v));
                                    win.refresh();
                                })
                                .flex_1(),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("login-captcha-input", model.captcha_code.clone())
                                .placeholder(l(locale, "短信验证码", "SMS verification code"))
                                .track_focus(f_cap)
                                .on_change(move |v, win, _| {
                                    b_cap.emit(&LoginAction::UpdateCaptcha(v));
                                    win.refresh();
                                })
                                .flex_1(),
                        )
                        .child(
                            BohrButton::new(
                                "login-send-captcha",
                                if cooldown > 0 {
                                    if locale.is_en() {
                                        format!("Resend in {cooldown}s")
                                    } else {
                                        format!("{cooldown}s 后重发")
                                    }
                                } else {
                                    l(locale, "发送验证码", "Send Code").to_string()
                                },
                            )
                            .disabled(model.busy || cooldown > 0 || model.phone.trim().is_empty())
                            .on_click(move |_, _, _| b_send.emit(&LoginAction::SendPhoneCaptcha)),
                        ),
                )
                .child(
                    BohrButton::new(
                        "login-captcha-submit",
                        l(locale, "验证码登录", "Sign In with Code"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(
                            model.busy
                                || model.phone.trim().is_empty()
                                || model.captcha_code.trim().is_empty(),
                        )
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitPhoneCaptcha)),
                )
                .into_any_element()
        }
        LoginMethod::Password => {
            let f_id = make_focus_handle("login-acc-id", window, cx);
            let f_pw = make_focus_handle("login-acc-pw", window, cx);
            let b_id = actions.clone();
            let b_pw = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    BohrInput::new("login-id-input", model.account_identifier.clone())
                        .placeholder(l(locale, "手机号或邮箱账号", "Phone number or email"))
                        .track_focus(f_id)
                        .on_change(move |v, win, _| {
                            b_id.emit(&LoginAction::UpdateIdentifier(v));
                            win.refresh();
                        }),
                )
                .child(render_secret_input(
                    "login-pw-input",
                    model.password_input.clone(),
                    l(locale, "输入密码", "Enter password"),
                    model.busy,
                    f_pw,
                    pal,
                    window,
                    move |v, win, _| {
                        b_pw.emit(&LoginAction::UpdatePassword(v));
                        win.refresh();
                    },
                    None,
                ))
                .child(
                    BohrButton::new("login-pw-submit", l(locale, "登录", "Sign In"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.account_identifier.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitPasswordLogin)),
                )
                .into_any_element()
        }
        LoginMethod::Cookie => {
            let f_ck = make_focus_handle("login-cookie", window, cx);
            let b_ck = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div().text_size(px(12.0)).text_color(pal.fg_muted).child(l(
                        locale,
                        "粘贴浏览器或桌面客户端的完整 Cookie（如包含 MUSIC_U=...; __csrf=...）",
                        "Paste the full Cookie from your browser or desktop client (e.g. MUSIC_U=...; __csrf=...)",
                    )),
                )
                .child(
                    BohrInput::new("login-cookie-input", model.cookie_input.clone())
                        .placeholder("MUSIC_U=...; __csrf=...")
                        .track_focus(f_ck)
                        .clearable(true)
                        .on_change(move |v, win, _| {
                            b_ck.emit(&LoginAction::UpdateCookie(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrButton::new(
                        "login-cookie-submit",
                        l(locale, "导入并验证 Cookie", "Import & Verify Cookie"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.cookie_input.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitCookieImport)),
                )
                .into_any_element()
        }
        LoginMethod::Server => {
            let f_url = make_focus_handle("login-srv-url", window, cx);
            let f_u = make_focus_handle("login-srv-user", window, cx);
            let f_p = make_focus_handle("login-srv-pw", window, cx);
            let b_url = actions.clone();
            let b_u = actions.clone();
            let b_p = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    BohrInput::new("login-srv-url-in", model.server_url.clone())
                        .placeholder("https://music.example.com/jellyfin")
                        .track_focus(f_url)
                        .on_change(move |v, win, _| {
                            b_url.emit(&LoginAction::UpdateServerUrl(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrInput::new("login-srv-u-in", model.server_username.clone())
                        .placeholder(l(locale, "用户名", "Username"))
                        .track_focus(f_u)
                        .on_change(move |v, win, _| {
                            b_u.emit(&LoginAction::UpdateServerUsername(v));
                            win.refresh();
                        }),
                )
                .child(render_secret_input(
                    "login-srv-p-in",
                    model.server_password.clone(),
                    l(locale, "密码", "Password"),
                    model.busy,
                    f_p,
                    pal,
                    window,
                    move |v, win, _| {
                        b_p.emit(&LoginAction::UpdateServerPassword(v));
                        win.refresh();
                    },
                    None,
                ))
                .child(
                    BohrButton::new(
                        "login-srv-submit",
                        l(locale, "连接服务器", "Connect Server"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.server_url.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitServerLogin)),
                )
                .into_any_element()
        }
    };

    hub_card(pal)
        .max_w(px(580.0))
        .mx_auto()
        .child(tabs)
        .child(form_body)
        .into_any_element()
}
