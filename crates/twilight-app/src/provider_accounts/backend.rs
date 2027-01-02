//! Provider responses are projected at the account boundary: cookies and QR keys must never
//! enter the shell snapshot, telemetry, or the native layout audit.
use gpui::http_client::Url;
use serde_json::Value;
use std::sync::{Arc, atomic::AtomicBool};
use twilight_core::{
    TwilightRuntime,
    twilight_plugins::{
        ncm::crypto::render_framed_qr_png_data_uri,
        types::{
            LoginExtraAction, QrStatusCodes, TwilightMediaProviderCapability,
            TwilightMediaProviderRegistration,
        },
    },
};

pub(super) type Provider = TwilightMediaProviderRegistration;
pub(super) type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Default)]
pub(super) struct Profile {
    pub name: String,
    pub uid: Option<String>,
    pub avatar: Option<String>,
    pub signature: String,
    pub follows: Option<String>,
    pub followers: Option<String>,
}
fn string_or_number(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
#[derive(Clone, Default)]
pub(super) struct Session {
    pub logged_in: bool,
    pub profile: Option<Profile>,
}
impl Session {
    pub fn parse(v: &Value) -> Result<Self> {
        let logged_in = v["loggedIn"].as_bool().ok_or("平台没有返回登录状态")?;
        Ok(Self {
            logged_in,
            profile: v
                .get("profile")
                .filter(|p| p.is_object() && logged_in)
                .map(|p| Profile {
                    name: p["nickname"].as_str().unwrap_or("").into(),
                    uid: twilight_core::provider_profile::account_id(p),
                    avatar: twilight_core::provider_profile::avatar_url(p).map(str::to_owned),
                    signature: p["signature"].as_str().unwrap_or("").trim().into(),
                    follows: string_or_number(&p["follows"]),
                    followers: string_or_number(&p["followeds"]),
                }),
        })
    }
    fn verified(&self, p: &Provider) -> bool {
        self.logged_in && (p.id != "ncm" || self.profile.is_some())
    }
}
#[derive(Clone)]
pub(super) struct Card {
    pub provider: Provider,
    pub state: Result<Session>,
    /// The provider has not answered yet, so `state` is only a placeholder.
    pub checking: bool,
}
/// Sources are shown as they answer: one slow provider must not hold back the others.
pub(super) enum Progress {
    Found(Vec<Card>),
    Checked(Card),
}
pub(super) fn supports(p: &Provider, method: &str) -> bool {
    p.supported_methods.iter().any(|m| m == method)
}
pub(super) fn ncm_qr_available(p: &Provider) -> bool {
    p.id == "ncm"
        && p.plugin_id == twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID
        && supports(p, "getQrLogin")
        && supports(p, "checkQrLogin")
}
pub(super) fn missing_webview_interface(error: &str) -> bool {
    // The plugin bridge carries strings. Match E_NOINTERFACE, not the localized Windows text.
    error.ends_with("(0x80004002)")
}
pub(super) fn settings_only(p: &Provider) -> bool {
    p.ui.as_ref().is_some_and(|u| u.auth_type == "settings") && !supports(p, "loginWithServer")
}
pub(super) fn extras(p: &Provider) -> impl Iterator<Item = &LoginExtraAction> {
    p.ui.iter()
        .flat_map(|u| u.login_extra_actions.iter().flatten())
        .filter(|a| supports(p, &a.method))
}
pub(super) fn login_capable(p: &Provider) -> bool {
    p.capabilities
        .contains(&TwilightMediaProviderCapability::Login)
}
pub(super) fn description(p: &Provider) -> String {
    if settings_only(p) {
        p.ui.as_ref()
            .and_then(|u| u.login_instructions.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "请在插件设置中配置服务地址和 API Key".into())
    } else {
        p.ui.as_ref()
            .and_then(|u| u.description.clone())
            .unwrap_or_else(|| "在线音源".into())
    }
}
fn clean_error(s: impl ToString) -> String {
    crate::provider_message::display(&s.to_string())
}

pub(super) async fn call(
    r: &TwilightRuntime,
    p: &Provider,
    method: &str,
    args: &[Value],
) -> Result<Value> {
    if !supports(p, method) {
        return Err(format!("{} 不支持此登录操作", p.name));
    }
    let epoch = r.plugin_manager().provider_epoch();
    still_registered(r, p).await?;
    let value = r
        .plugin_manager()
        .invoke_provider(&p.plugin_id, &p.id, method, args, None)
        .await
        .map_err(clean_error)?;
    if r.plugin_manager().provider_epoch() != epoch {
        still_registered(r, p).await?;
    }
    Ok(value)
}
async fn still_registered(r: &TwilightRuntime, p: &Provider) -> Result<()> {
    if r.plugin_manager()
        .list_providers_in_registration_order()
        .await
        .iter()
        .any(|a| a.id == p.id && a.plugin_id == p.plugin_id && login_capable(a))
    {
        Ok(())
    } else {
        Err("登录平台已停用".into())
    }
}
pub(super) async fn session(r: &TwilightRuntime, p: &Provider) -> Result<Session> {
    if !supports(p, "checkLogin") {
        return Ok(Session::default());
    }
    Session::parse(&call(r, p, "checkLogin", &[]).await?)
}
pub(super) async fn verify(
    r: &TwilightRuntime,
    p: &Provider,
    verified: Option<Value>,
) -> Result<Session> {
    if let Some(v) = verified.as_ref()
        && let Ok(s) = Session::parse(v)
        && s.verified(p)
    {
        return Ok(s);
    }
    let s = session(r, p).await?;
    if s.verified(p) {
        Ok(s)
    } else {
        Err("登录状态暂时无法确认，请重试".into())
    }
}
#[cfg(test)]
pub(super) async fn discover(
    r: Arc<TwilightRuntime>,
    cancel: Arc<AtomicBool>,
) -> Result<Vec<Card>> {
    discover_with(r, cancel, |_| ()).await
}
pub(super) async fn discover_with(
    r: Arc<TwilightRuntime>,
    cancel: Arc<AtomicBool>,
    progress: impl Fn(Progress),
) -> Result<Vec<Card>> {
    loop {
        let (regs, warnings) = r
            .collection_sources(cancel.clone())
            .await
            .map_err(clean_error)?;
        let regs: Vec<_> = regs.into_iter().filter(login_capable).collect();
        if regs.is_empty() && !warnings.is_empty() {
            return Err(warnings.join("；"));
        }
        progress(Progress::Found(
            regs.iter()
                .map(|p| Card {
                    provider: p.clone(),
                    state: Ok(Session::default()),
                    checking: true,
                })
                .collect(),
        ));
        let mut checking = tokio::task::JoinSet::new();
        for (i, p) in regs.into_iter().enumerate() {
            let r = r.clone();
            checking.spawn(async move {
                let state = session(&r, &p).await;
                (i, Card { provider: p, state, checking: false })
            });
        }
        let mut cards = Vec::new();
        while let Some(c) = checking.join_next().await {
            let card = c.map_err(clean_error)?;
            progress(Progress::Checked(card.1.clone()));
            cards.push(card);
        }
        cards.sort_by_key(|c| c.0);
        let current = r
            .plugin_manager()
            .list_providers_in_registration_order()
            .await;
        if current
            .iter()
            .filter(|p| login_capable(p))
            .eq(cards.iter().map(|(_, c)| &c.provider))
        {
            return Ok(cards.into_iter().map(|(_, c)| c).collect());
        }
    }
}
pub(super) async fn official(r: &TwilightRuntime, p: &Provider, method: &str) -> Result<Session> {
    let out = r
        .plugin_manager()
        .invoke_login_action(&p.plugin_id, &p.id, method)
        .await
        .map_err(clean_error)?;
    if out["loggedIn"] == false {
        return Err("登录会话未建立，请重新打开官方登录窗口".into());
    }
    still_registered(r, p).await?;
    verify(r, p, Some(out)).await
}
pub(super) fn server_url_valid(s: &str) -> bool {
    Url::parse(s.trim())
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}
pub(super) async fn server(
    r: &TwilightRuntime,
    p: &Provider,
    args: [String; 3],
) -> Result<Session> {
    let [url, user, secret] = args;
    let args = [Value::from(url), Value::from(user), Value::from(secret)];
    let result = r.plugin_manager().login_with_server_account(&p.plugin_id,&p.id,&args).await.map_err(clean_error).map_err(|e| {
        // A badly behaved plugin may echo form values in its exception.
        let secret = args[2].as_str().unwrap_or("");
        let e = if secret.is_empty() {
            e
        } else {
            e.replace(secret, "••••")
        };
        normalize_error(e)
    })?;
    if result["loggedIn"] != true {
        return Err("登录未成功，请检查服务器地址和账号".into());
    }
    verify(r, p, Some(result)).await
}
fn normalize_error(s: String) -> String {
    if s.contains("301") {
        "登录态无效或接口缓存了未登录结果，请等待 2 分钟或重新生成登录请求".into()
    } else if ["安全风险", "设备环境异常", "操作已拦截"]
        .iter()
        .any(|w| s.contains(w))
    {
        "网易云拦截了当前网络或设备环境。请停止频繁重试，切换网络/设备或按官方提示 24 小时后再试。"
            .into()
    } else if ["503", "高频", "风控"].iter().any(|w| s.contains(w)) {
        "登录接口触发高频或风控限制，请等待几分钟后再试".into()
    } else if s.contains("460") {
        "当前网络环境被网易云限制，请切换网络或稍后重试".into()
    } else if [
        "fetch failed",
        "failed to fetch",
        "enotfound",
        "econnrefused",
        "etimedout",
        "network",
        "offline",
    ]
    .iter()
    .any(|w| s.to_lowercase().contains(w))
    {
        "网络不可用，请检查服务器地址和网络后重试".into()
    } else {
        s
    }
}
pub(super) struct Qr {
    pub key: String,
    pub image: Option<Arc<gpui::Image>>,
    pub auth_url: Option<String>,
}
pub(super) fn safe_auth_url(s: &str) -> bool {
    s.len() <= 8192
        && !s.contains(['\0', '\n', '\r'])
        && Url::parse(s).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}
pub(super) async fn create_qr(r: &TwilightRuntime, p: &Provider) -> Result<Qr> {
    let value = call(r, p, "getQrLogin", &[]).await?;
    let key = value["key"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("获取 {} 登录信息失败", p.name))?;
    let content = value["qrContent"].as_str().filter(|s| !s.is_empty());
    let browser =
        p.ui.as_ref()
            .is_some_and(|u| u.show_browser_button == Some(true));
    let auth_url = if browser {
        Some(
            content
                .filter(|s| safe_auth_url(s))
                .ok_or("平台未返回安全的浏览器授权地址")?
                .into(),
        )
    } else {
        None
    };
    let image = if browser {
        None
    } else {
        let generated;
        let uri = if let Some(uri) = value["imageDataUrl"].as_str().filter(|s| !s.is_empty()) {
            uri
        } else {
            generated =
                render_framed_qr_png_data_uri(content.unwrap_or(key), 6).map_err(clean_error)?;
            &generated
        };
        let (format, bytes) =
            twilight_ui::icons::decode_data_uri_asset(uri).ok_or("平台返回的二维码图片无效")?;
        Some(Arc::new(gpui::Image::from_bytes(format, bytes)))
    };
    Ok(Qr {
        key: key.into(),
        image,
        auth_url,
    })
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scan {
    Waiting,
    Scanned,
    Expired,
    Success,
    Unknown,
}
pub(super) fn scan(value: &Value, codes: Option<&QrStatusCodes>) -> Result<Scan> {
    let default = QrStatusCodes {
        waiting: 801,
        scanned: Some(802),
        expired: 800,
        denied: None,
        success: 803,
    };
    let c = codes.unwrap_or(&default);
    let code = value["code"].as_i64().ok_or("平台未返回二维码状态")?;
    if code == c.expired || c.denied == Some(code) {
        Ok(Scan::Expired)
    } else if code == c.waiting {
        Ok(Scan::Waiting)
    } else if c.scanned == Some(code) {
        Ok(Scan::Scanned)
    } else if code == c.success {
        Ok(Scan::Success)
    } else if matches!(code, -1 | 301 | 502 | 503 | 460) {
        Err(value["message"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(match code {
                301 => "登录态无效或接口缓存了未登录结果，请重新登录或等待 2 分钟后重试",
                502 => "二维码状态检查失败，请刷新二维码后重试",
                503 => "登录接口触发高频限制，请等待几分钟后再试",
                460 => "当前网络环境被网易云限制，请切换网络或稍后重试",
                _ => "二维码登录状态异常，请刷新二维码后重试",
            })
            .to_string())
    } else {
        Ok(Scan::Unknown)
    }
}
