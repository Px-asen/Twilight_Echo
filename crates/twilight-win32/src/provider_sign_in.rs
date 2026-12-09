//! Official provider authorization is a private WebView2 session, never the user's browser profile.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot::{Receiver, error::TryRecvError};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};
const OFFICIAL: &str = "https://music.163.com/#/login";
const CANCEL: &str = "已取消网易云官方登录";
const QQ_OFFICIAL: &str = "https://y.qq.com/n/ryqq/";
const QQ_CANCEL: &str = "已取消 QQ 音乐官方登录";

#[derive(Clone, Copy)]
struct SignInSpec {
    title: &'static str,
    initial_url: &'static str,
    cookie_url: &'static str,
    cancel_msg: &'static str,
    timeout_msg: &'static str,
    origin_ok: fn(&str) -> bool,
    cookie_names: &'static [&'static str],
    extract: fn(Vec<(String, String, String)>) -> Option<String>,
}

const NCM_SPEC: SignInSpec = SignInSpec {
    title: "网易云音乐登录",
    initial_url: OFFICIAL,
    cookie_url: "https://music.163.com/",
    cancel_msg: CANCEL,
    timeout_msg: "网易云官方登录超时",
    origin_ok,
    cookie_names: &["MUSIC_U", "__csrf", "NMTID", "MUSIC_A"],
    extract: ncm_session_value,
};

const NCM_SPEC_EN: SignInSpec = SignInSpec {
    title: "NetEase Cloud Music Sign-In",
    initial_url: OFFICIAL,
    cookie_url: "https://music.163.com/",
    cancel_msg: "NetEase Cloud Music official sign-in cancelled",
    timeout_msg: "NetEase Cloud Music official sign-in timed out",
    origin_ok,
    cookie_names: &["MUSIC_U", "__csrf", "NMTID", "MUSIC_A"],
    extract: ncm_session_value,
};

const QQ_SPEC: SignInSpec = SignInSpec {
    title: "QQ 音乐登录",
    initial_url: QQ_OFFICIAL,
    cookie_url: "https://y.qq.com/",
    cancel_msg: QQ_CANCEL,
    timeout_msg: "QQ 音乐官方登录超时",
    origin_ok: qq_origin_ok,
    cookie_names: &[
        "login_type",
        "qqmusic_uin",
        "wxuin",
        "uin",
        "qqmusic_key",
        "qm_keyst",
    ],
    extract: qq_session_value,
};

const QQ_SPEC_EN: SignInSpec = SignInSpec {
    title: "QQ Music Sign-In",
    initial_url: QQ_OFFICIAL,
    cookie_url: "https://y.qq.com/",
    cancel_msg: "QQ Music official sign-in cancelled",
    timeout_msg: "QQ Music official sign-in timed out",
    origin_ok: qq_origin_ok,
    cookie_names: &[
        "login_type",
        "qqmusic_uin",
        "wxuin",
        "uin",
        "qqmusic_key",
        "qm_keyst",
    ],
    extract: qq_session_value,
};

fn origin_ok(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.host_str()
                .is_some_and(|h| h == "music.163.com" || h.ends_with(".music.163.com"))
    })
}
fn qq_origin_ok(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.host_str().is_some_and(|h| {
                matches!(
                    h,
                    "y.qq.com" | "graph.qq.com" | "open.weixin.qq.com" | "ssl.ptlogin2.graph.qq.com"
                ) || h.ends_with(".ptlogin2.qq.com")
            })
    })
}
pub fn available() -> bool {
    let mut p = PWSTR::null();
    unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut p) }.is_ok()
        && !take_pwstr(p).is_empty()
}
pub fn open(
    cancel: Receiver<()>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
    open_for_locale(cancel, crate::locale::active_locale())
}
pub fn open_for_locale(
    cancel: Receiver<()>,
    locale: crate::locale::Win32Locale,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
    let spec = if locale.is_en() { NCM_SPEC_EN } else { NCM_SPEC };
    open_with(cancel, spec, display_official)
}
pub fn open_qqmusic(
    cancel: Receiver<()>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
    open_qqmusic_for_locale(cancel, crate::locale::active_locale())
}
pub fn open_qqmusic_for_locale(
    cancel: Receiver<()>,
    locale: crate::locale::Win32Locale,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
    let spec = if locale.is_en() { QQ_SPEC_EN } else { QQ_SPEC };
    open_with(cancel, spec, display_official)
}
fn open_with(
    cancel: Receiver<()>,
    spec: SignInSpec,
    start: StartDialog,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
    Box::pin(async move {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let cancel_fallback = spec.cancel_msg;
        std::thread::Builder::new()
            .name("Twilight provider sign-in".into())
            .spawn(move || {
                let _ = tx.send(run(cancel, spec, start).map_err(|e| e.to_string()));
            })
            .map_err(|e| e.to_string())?;
        rx.await.map_err(|_| cancel_fallback.to_owned())?
    })
}
type E = Box<dyn std::error::Error>;
type Result<T, E> = std::result::Result<T, E>;
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Frame(HWND);
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
struct Browser(ICoreWebView2Controller);
impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}
struct Session {
    h: HWND,
    deadline: Instant,
    cancel: Receiver<()>,
    cancel_msg: &'static str,
    timeout_msg: &'static str,
}
impl Session {
    fn check(&mut self) -> Result<(), E> {
        if !matches!(self.cancel.try_recv(), Err(TryRecvError::Empty))
            || !unsafe { IsWindow(Some(self.h)).as_bool() }
        {
            return Err(self.cancel_msg.into());
        }
        if Instant::now() >= self.deadline {
            return Err(self.timeout_msg.into());
        }
        Ok(())
    }
    fn pump(&mut self) -> Result<(), E> {
        self.check()?;
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Err(self.cancel_msg.into());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = MsgWaitForMultipleObjectsEx(None, 32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        Ok(())
    }
    fn wait<T>(&mut self, slot: &RefCell<Option<windows::core::Result<T>>>) -> Result<T, E> {
        loop {
            self.check()?;
            if let Some(v) = slot.borrow_mut().take() {
                return Ok(v?);
            }
            self.pump()?
        }
    }
}
// The provider's own four session values, from this dialog's in-private profile only.
fn ncm_session_value(rows: Vec<(String, String, String)>) -> Option<String> {
    session_value(rows)
}
fn session_value(rows: impl IntoIterator<Item = (String, String, String)>) -> Option<String> {
    let mut values = std::collections::BTreeMap::new();
    for (name, domain, value) in rows {
        if matches!(name.as_str(), "MUSIC_U" | "__csrf" | "NMTID" | "MUSIC_A")
            && domain.trim_start_matches('.') == "music.163.com"
            && !value.is_empty()
            && !value.contains([';', '\r', '\n'])
        {
            values.insert(name, value);
        }
    }
    values.contains_key("MUSIC_U").then(|| {
        values
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")
    })
}
fn qq_session_value(rows: Vec<(String, String, String)>) -> Option<String> {
    let mut values = std::collections::BTreeMap::new();
    for (name, domain, value) in rows {
        let host = domain.trim_start_matches('.');
        if (host == "qq.com" || host.ends_with(".qq.com"))
            && !value.is_empty()
            && !value.contains([';', '\r', '\n'])
        {
            values.insert(name, value);
        }
    }
    let account_type = values.get("login_type")?.as_str();
    if account_type != "1" && account_type != "2" {
        return None;
    }
    let raw_id = values
        .get("qqmusic_uin")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            values.get(if account_type == "2" { "wxuin" } else { "uin" })
        })?;
    let musicid = raw_id.strip_prefix('o').unwrap_or(raw_id);
    if musicid.is_empty()
        || musicid.len() > 20
        || !musicid.bytes().all(|b| b.is_ascii_digit())
        || musicid.bytes().all(|b| b == b'0')
    {
        return None;
    }
    let musickey = values
        .get("qqmusic_key")
        .filter(|s| !s.is_empty())
        .or_else(|| values.get("qm_keyst").filter(|s| !s.is_empty()))?;
    let login_type: u8 = if account_type == "2" { 1 } else { 2 };
    Some(
        serde_json::json!({
            "musicid": musicid,
            "str_musicid": musicid,
            "musickey": musickey,
            "loginType": login_type
        })
        .to_string(),
    )
}
fn property(
    f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut s = PWSTR::null();
    f(&mut s)?;
    Ok(take_pwstr(s))
}
fn owned_foreground() -> Option<HWND> {
    unsafe {
        let h = GetForegroundWindow();
        let mut owner = 0;
        GetWindowThreadProcessId(h, Some(&mut owner));
        (owner == std::process::id()).then_some(h)
    }
}
type StartDialog =
    fn(&ICoreWebView2, &ICoreWebView2CookieManager, HWND, &SignInSpec) -> windows::core::Result<()>;
fn display_official(
    web: &ICoreWebView2,
    _: &ICoreWebView2CookieManager,
    h: HWND,
    spec: &SignInSpec,
) -> windows::core::Result<()> {
    unsafe {
        web.Navigate(&HSTRING::from(spec.initial_url))?;
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
    }
    Ok(())
}
fn external(raw: &str) {
    if raw.len() <= 8192
        && !raw.contains(['\r', '\n', '\0'])
        && url::Url::parse(raw).is_ok_and(|u| {
            u.scheme() == "https"
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
    {
        unsafe {
            let _ = windows::Win32::UI::Shell::ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(raw),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}
fn run(cancel: Receiver<()>, spec: SignInSpec, start: StartDialog) -> Result<String, E> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let directory = tempfile::Builder::new()
            .prefix("twilight-private-provider-")
            .tempdir()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("TwilightProviderSignIn");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let owner = owned_foreground();
        let dpi = owner.map(|h| GetDpiForWindow(h)).unwrap_or(96).max(96) as i32;
        let frame = Frame(CreateWindowExW(
            Default::default(),
            class,
            &HSTRING::from(spec.title),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            920 * dpi / 96,
            680 * dpi / 96,
            owner,
            None,
            Some(instance),
            None,
        )?);
        let h = frame.0;
        let mut s = Session {
            h,
            deadline: Instant::now() + Duration::from_secs(180),
            cancel,
            cancel_msg: spec.cancel_msg,
            timeout_msg: spec.timeout_msg,
        };
        s.check()?;
        let out = Rc::new(RefCell::new(None));
        let tx = out.clone();
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(directory.path().as_os_str()),
            None,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |ok, e| {
                *tx.borrow_mut() =
                    Some(ok.and_then(|()| e.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let env: ICoreWebView2Environment10 = s.wait(&out)?.cast()?;
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        let out = Rc::new(RefCell::new(None));
        let tx = out.clone();
        env.CreateCoreWebView2ControllerWithOptions(
            h,
            &options,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |ok, c| {
                *tx.borrow_mut() =
                    Some(ok.and_then(|()| c.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let controller = Browser(s.wait(&out)?);
        let web = controller.0.CoreWebView2()?;
        let settings = web.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        let settings: ICoreWebView2Settings4 = settings.cast()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        let mut token = 0;
        let guard_nav = spec.origin_ok;
        let guard_new = spec.origin_ok;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let raw = property(|p| a.Uri(p))?;
                    if !guard_nav(&raw) {
                        a.SetCancel(true)?;
                        let mut user = Default::default();
                        a.IsUserInitiated(&mut user)?;
                        if user.as_bool() {
                            external(&raw);
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                    let raw = property(|p| a.Uri(p))?;
                    if guard_new(&raw)
                        && let Some(sender) = sender
                    {
                        sender.Navigate(&HSTRING::from(raw))?
                    } else if !guard_new(&raw) {
                        let mut user = Default::default();
                        a.IsUserInitiated(&mut user)?;
                        if user.as_bool() {
                            external(&raw);
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, a| {
                if let Some(a) = a {
                    a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let cookies = web.cast::<ICoreWebView2_2>()?.CookieManager()?;
        let mut bounds = RECT::default();
        GetClientRect(h, &mut bounds)?;
        controller.0.SetBounds(bounds)?;
        controller.0.SetIsVisible(true)?;
        start(&web, &cookies, h, &spec)?;
        let mut next = Instant::now();
        let pending = Rc::new(Cell::new(false));
        let result = Rc::new(RefCell::new(None));
        loop {
            s.pump()?;
            if let Some(v) = result.borrow_mut().take() {
                return Ok(v);
            }
            let mut b = RECT::default();
            GetClientRect(h, &mut b)?;
            if b != bounds {
                controller.0.SetBounds(b)?;
                bounds = b;
            }
            if !pending.get() && Instant::now() >= next {
                next = Instant::now() + Duration::from_millis(700);
                pending.set(true);
                let p = pending.clone();
                let res = result.clone();
                let cookie_names = spec.cookie_names;
                let extract = spec.extract;
                cookies.GetCookies(
                    &HSTRING::from(spec.cookie_url),
                    &GetCookiesCompletedHandler::create(Box::new(move |ok, list| {
                        p.set(false);
                        ok?;
                        if let Some(list) = list {
                            let mut n = 0;
                            list.Count(&mut n)?;
                            let mut rows = vec![];
                            for i in 0..n {
                                let c = list.GetValueAtIndex(i)?;
                                let name = property(|p| c.Name(p))?;
                                if cookie_names.contains(&name.as_str()) {
                                    rows.push((
                                        name,
                                        property(|p| c.Domain(p))?,
                                        property(|p| c.Value(p))?,
                                    ));
                                }
                            }
                            *res.borrow_mut() = extract(rows);
                        }
                        Ok(())
                    })),
                )?;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_dialog_reads_its_own_session_without_opening_the_official_site() {
        fn fixture(
            _: &ICoreWebView2,
            jar: &ICoreWebView2CookieManager,
            _: HWND,
            _: &SignInSpec,
        ) -> windows::core::Result<()> {
            unsafe {
                let c = jar.CreateCookie(
                    w!("MUSIC_U"),
                    w!("disposable-fixture"),
                    w!(".music.163.com"),
                    w!("/"),
                )?;
                jar.AddOrUpdateCookie(&c)
            }
        }
        let (_keep, rx) = tokio::sync::oneshot::channel();
        assert_eq!(run(rx, NCM_SPEC, fixture).unwrap(), "MUSIC_U=disposable-fixture");
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = tx.send(());
        assert_eq!(run(rx, NCM_SPEC, fixture).unwrap_err().to_string(), CANCEL);
    }
    #[test]
    fn official_origin_and_private_session_boundary() {
        assert!(origin_ok(OFFICIAL));
        assert!(origin_ok("https://log.music.163.com/w"));
        for bad in [
            "file:///music.163.com/",
            "https://music.163.com.example/",
            "http://music.163.com/",
            "https://a@music.163.com/",
        ] {
            assert!(!origin_ok(bad));
        }
        let r = |k: &str, d: &str, v: &str| (k.to_owned(), d.to_owned(), v.to_owned());
        assert!(
            session_value([
                r("MUSIC_A", "music.163.com", "guest"),
                r("MUSIC_U", "example.com", "ignore")
            ])
            .is_none()
        );
        assert_eq!(
            session_value([
                r("unrelated", "music.163.com", "drop"),
                r("MUSIC_U", ".music.163.com", "fixture")
            ])
            .as_deref(),
            Some("MUSIC_U=fixture")
        );
    }
    #[test]
    fn qqmusic_origin_and_cookie_credential_extraction() {
        assert_eq!(QQ_SPEC.title, "QQ 音乐登录");
        assert_eq!(QQ_SPEC.initial_url, QQ_OFFICIAL);
        assert_eq!(QQ_SPEC.cookie_url, "https://y.qq.com/");
        assert!(QQ_SPEC.cookie_names.contains(&"qqmusic_key"));
        assert!(QQ_SPEC.cookie_names.contains(&"qm_keyst"));
        assert!(qq_origin_ok(QQ_OFFICIAL));
        assert!(qq_origin_ok("https://graph.qq.com/oauth2.0/authorize"));
        assert!(qq_origin_ok("https://open.weixin.qq.com/connect/qrconnect"));
        assert!(qq_origin_ok("https://xui.ptlogin2.qq.com/cgi-bin/xlogin"));
        for bad in [
            "http://y.qq.com/",
            "https://y.qq.com.evil.example/",
            "https://user@y.qq.com/",
            "https://music.163.com/",
        ] {
            assert!(!qq_origin_ok(bad));
        }
        let r = |k: &str, d: &str, v: &str| (k.to_owned(), d.to_owned(), v.to_owned());
        assert!(qq_session_value(vec![
            r("login_type", ".y.qq.com", "1"),
            r("qqmusic_uin", ".y.qq.com", "00000"),
            r("qqmusic_key", ".y.qq.com", "valid"),
        ]).is_none());
        let extracted: serde_json::Value = serde_json::from_str(
            &qq_session_value(vec![
                r("login_type", ".y.qq.com", "2"),
                r("wxuin", ".qq.com", "o123456789"),
                r("qm_keyst", ".y.qq.com", "wx_secret_key"),
            ])
            .expect("valid wx qq credential"),
        )
        .unwrap();
        assert_eq!(extracted["musicid"], "123456789");
        assert_eq!(extracted["str_musicid"], "123456789");
        assert_eq!(extracted["musickey"], "wx_secret_key");
        assert_eq!(extracted["loginType"], 1);
    }
}
