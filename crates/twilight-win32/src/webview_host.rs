//! Isolated, permission-gated WebView2 host for:
//! 1. Third-party `HtmlBridge` plugin experiences (`https://<plugin_id>.plugin-ui.twilight.local/<version>/<entry>`),
//!    with strict path/symlink containment, MIME allowlist, CSP, `MessageChannel` RPC shim,
//!    and `EXPERIENCE_METHOD_PERMISSIONS` + payload-byte + 16-in-flight enforcement.
//! 2. Wallpaper Engine `web` / `scene` modes (`http://127.0.0.1:3100/...`), muted audio,
//!    offscreen `CapturePreview` frame streaming into `MvVideoSurface` (keeping GPUI chrome on top),
//!    and interactive `WS_CHILD` HWND mode when `interactive == true`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::result::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TryRecvError};
use serde_json::{Value, json};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, CapturePreviewCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, ScriptDialogOpeningEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler, MoveFocusRequestedEventHandler, FocusChangedEventHandler,
};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::error::{ComApartmentGuard, Win32Error, Win32Result};
use crate::locale::active_locale;
use crate::wallpaper_engine::{ClampedWallpaperLayout, WallpaperFit, WallpaperQuality};

pub use crate::webview_protocol::*;
/// Probes whether WebView2 Runtime is installed and enabled.
///
/// Honors `TWILIGHT_DISABLE_WEBVIEW2=1` for headless/fallback verification.
pub fn is_webview2_available() -> bool {
    if std::env::var("TWILIGHT_DISABLE_WEBVIEW2")
        .ok()
        .is_some_and(|v| v.trim() == "1")
    {
        return false;
    }
    crate::provider_sign_in::available()
}

pub fn open_external_https_url(raw: &str) -> bool {
    if !validate_external_https_url(raw) {
        return false;
    }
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
    true
}


// ============================================================================
// Shared Win32 / WebView2 Helpers
// ============================================================================

fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let out = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast())) };
    out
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

/// Finds the primary visible `Twilight Echo` window on the current UI thread without
/// re-entrantly borrowing GPUI entities.
pub fn find_current_thread_main_window() -> Option<isize> {
    struct Search {
        found: Option<HWND>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut Search) };
        if unsafe { !IsWindowVisible(hwnd).as_bool() } {
            return BOOL(1);
        }
        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let mut buf = [0u16; 128];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title.contains("Twilight Echo") {
                state.found = Some(hwnd);
                return BOOL(0);
            }
        }
        if state.found.is_none() {
            state.found = Some(hwnd);
        }
        BOOL(1)
    }
    let mut search = Search { found: None };
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(enum_proc),
            LPARAM(&mut search as *mut Search as isize),
        );
    }
    search.found.map(|h| h.0 as isize)
}

unsafe extern "system" fn wnd_proc_default(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

struct FrameWindow(HWND);
impl Drop for FrameWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

struct BrowserController(ICoreWebView2Controller);
impl Drop for BrowserController {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}

fn pump_sta_messages() -> bool {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = MsgWaitForMultipleObjectsEx(None, 16, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    true
}

fn wait_com_slot<T>(
    hwnd: HWND,
    slot: &RefCell<Option<windows::core::Result<T>>>,
    shutdown: &AtomicBool,
) -> Win32Result<T> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if shutdown.load(Ordering::Acquire) || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return Err(Win32Error::InvalidState(
                active_locale()
                    .l(
                        "WebView2 宿主窗口在初始化完成前关闭",
                        "WebView2 host window closed before initialization completed",
                    )
                    .into(),
            ));
        }
        if Instant::now() >= deadline {
            return Err(Win32Error::Timeout(
                active_locale()
                    .l("WebView2 初始化超时", "WebView2 initialization timed out")
                    .into(),
            ));
        }
        if let Some(res) = slot.borrow_mut().take() {
            return res.map_err(Into::into);
        }
        if !pump_sta_messages() {
            return Err(Win32Error::InvalidState(
                active_locale()
                    .l("WebView2 消息循环退出", "WebView2 message loop exited")
                    .into(),
            ));
        }
    }
}

fn configure_hardened_settings(web: &ICoreWebView2, enable_web_message: bool) -> Win32Result<()> {
    unsafe {
        let settings = web.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(enable_web_message)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsScriptEnabled(true)?;
        settings.SetIsStatusBarEnabled(false)?;
        if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
            settings4.SetIsPasswordAutosaveEnabled(false)?;
            settings4.SetIsGeneralAutofillEnabled(false)?;
        }
    }
    Ok(())
}

fn install_download_and_permission_guards(web: &ICoreWebView2) -> Win32Result<()> {
    unsafe {
        let mut token = 0i64;
        if let Ok(web4) = web.cast::<ICoreWebView2_4>() {
            web4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(a) = args {
                        a.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    let _ = a.Accept();
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

// ============================================================================
// HtmlBridge Isolated WebView2 Host
// ============================================================================

pub fn spawn_isolated_experience_webview(
    spec: IsolatedWebViewSpec,
) -> Win32Result<IsolatedWebViewHandle> {
    if !is_webview2_available() {
        return Err(Win32Error::InvalidState(
            active_locale()
                .l("WebView2 运行时不可用", "WebView2 Runtime is unavailable")
                .into(),
        ));
    }
    let entry_url = experience_entry_url(&spec.plugin_id, &spec.version, &spec.entry_rel)?;
    let expected_origin = experience_origin(&spec.plugin_id)?;
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_bg = shutdown.clone();

    let join = std::thread::Builder::new()
        .name(format!("TwilightExperience-{}", spec.plugin_id))
        .spawn(move || {
            let res = run_isolated_experience_sta(
                spec,
                entry_url,
                expected_origin,
                cmd_rx,
                event_tx.clone(),
                shutdown_bg,
            );
            if let Err(err) = res {
                let _ = event_tx.send(WebViewHostEvent::Error(err.to_string()));
                let _ = event_tx.send(WebViewHostEvent::Closed(Some(err.to_string())));
            } else {
                let _ = event_tx.send(WebViewHostEvent::Closed(None));
            }
        })
        .map_err(|e| Win32Error::Message(format!("spawn WebView2 STA thread failed: {e}")))?;

    Ok(IsolatedWebViewHandle {
        cmd_tx,
        event_rx,
        shutdown,
        join: Some(join),
    })
}

fn create_mem_stream(bytes: &[u8]) -> Win32Result<IStream> {
    let stream = unsafe { SHCreateMemStream(Some(bytes)) }.ok_or_else(|| {
        Win32Error::Message("SHCreateMemStream failed creating WebResourceResponse stream".into())
    })?;
    Ok(stream)
}

fn format_response_headers(headers: &[(&str, String)]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn run_isolated_experience_sta(
    spec: IsolatedWebViewSpec,
    entry_url: String,
    expected_origin: String,
    cmd_rx: Receiver<WebViewHostCommand>,
    event_tx: Sender<WebViewHostEvent>,
    shutdown: Arc<AtomicBool>,
) -> Win32Result<()> {
    let _com = ComApartmentGuard::init_sta()?;
    // Child HWND coordinates must use the same DPI awareness as the GPUI parent.
    // Otherwise Windows virtualizes the STA's coordinates a second time.
    let _dpi = ExperienceDpiGuard::new(spec.embedded.map(|p|HWND(p.parent as *mut _)));
    let _ = event_tx.send(WebViewHostEvent::Connecting);
    let profile_dir = tempfile::Builder::new()
        .prefix("twilight-experience-wv2-")
        .tempdir()?;

    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("TwilightIsolatedExperience");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wnd_proc_default),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let mut embedded = spec.embedded;
        let owner = embedded.map(|p| HWND(p.parent as *mut _)).or_else(owned_foreground);
        let dpi = owner.map(|h| GetDpiForWindow(h)).unwrap_or(96).max(96) as i32;
        let width = spec.width.max(640) * dpi / 96;
        let height = spec.height.max(480) * dpi / 96;
        let frame = FrameWindow(CreateWindowExW(
            Default::default(),
            class,
            &HSTRING::from(spec.title.as_str()),
            if embedded.is_some() { WS_CHILD | WS_CLIPSIBLINGS } else { WS_OVERLAPPEDWINDOW },
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            owner,
            None,
            Some(instance),
            None,
        )?);
        let hwnd = frame.0;

        let env_slot = Rc::new(RefCell::new(None));
        let env_tx = env_slot.clone();
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(profile_dir.path().as_os_str()),
            None,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |ok, env| {
                *env_tx.borrow_mut() =
                    Some(ok.and_then(|()| env.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let env: ICoreWebView2Environment10 = wait_com_slot(hwnd, &env_slot, &shutdown)?.cast()?;
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;

        let ctrl_slot = Rc::new(RefCell::new(None));
        let ctrl_tx = ctrl_slot.clone();
        env.CreateCoreWebView2ControllerWithOptions(
            hwnd,
            &options,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |ok, ctrl| {
                *ctrl_tx.borrow_mut() =
                    Some(ok.and_then(|()| ctrl.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let controller = BrowserController(wait_com_slot(hwnd, &ctrl_slot, &shutdown)?);
        let web = controller.0.CoreWebView2()?;

        configure_hardened_settings(&web, true)?;
        install_download_and_permission_guards(&web)?;

        if embedded.is_some() {
            let focus_tx=event_tx.clone();let mut focus_token=0;
            controller.0.add_MoveFocusRequested(&MoveFocusRequestedEventHandler::create(Box::new(move|_,args|{
                if let Some(args)=args {let mut reason=COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT;args.Reason(&mut reason)?;args.SetHandled(true)?;let _=focus_tx.send(WebViewHostEvent::MoveFocus{backward:reason==COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS});}Ok(())
            })),&mut focus_token)?;
            let focus_tx=event_tx.clone();
            controller.0.add_GotFocus(&FocusChangedEventHandler::create(Box::new(move|_,_|{let _=focus_tx.send(WebViewHostEvent::Focused);Ok(())})),&mut focus_token)?;
        }

        let filter_pattern = format!("{expected_origin}/*");
        web.AddWebResourceRequestedFilter(
            &HSTRING::from(filter_pattern.as_str()),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        let res_cfg = ExperienceResourceConfig {
            plugin_id: spec.plugin_id.clone(),
            version: spec.version.clone(),
            version_root: spec.version_root.clone(),
            entry_rel: spec.entry_rel.clone(),
        };
        let env_for_res: ICoreWebView2Environment = env.cast()?;
        let cover_roots=spec.cover_roots.clone();
        let allow_covers=spec.permissions.iter().any(|p|matches!(p.as_str(),"library:read"|"player:observe"));
        let mut token = 0i64;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let req = args.Request()?;
                let raw_uri = property(|p| req.Uri(p))?;
                let method = property(|p| req.Method(p))?;
                let resource=if allow_covers && url::Url::parse(&raw_uri).is_ok_and(|u|u.path().starts_with("/_covers/")) {
                    resolve_experience_cover(&res_cfg.plugin_id,&cover_roots,&raw_uri,&method)
                }else{resolve_experience_resource(&res_cfg, &raw_uri, &method)};
                let resp = match resource {
                    Ok(resolved) => {
                        let stream = create_mem_stream(&resolved.body)
                            .map_err(|_| windows::core::Error::empty())?;
                        let hdr_str = format_response_headers(&resolved.headers);
                        env_for_res.CreateWebResourceResponse(
                            &stream,
                            200,
                            w!("OK"),
                            &HSTRING::from(hdr_str.as_str()),
                        )?
                    }
                    Err(reject) => {
                        let stream = create_mem_stream(&[])
                            .map_err(|_| windows::core::Error::empty())?;
                        let reason = match reject.status {
                            405 => "Method Not Allowed",
                            413 => "Payload Too Large",
                            404 => "Not Found",
                            _ => "Forbidden",
                        };
                        env_for_res.CreateWebResourceResponse(
                            &stream,
                            reject.status as i32,
                            &HSTRING::from(reason),
                            w!("X-Content-Type-Options: nosniff\r\nCache-Control: no-store"),
                        )?
                    }
                };
                args.SetResponse(&resp)?;
                Ok(())
            })),
            &mut token,
        )?;

        let connected = Rc::new(Cell::new(false));
        let in_flight = Rc::new(Cell::new(0usize));
        let document = Rc::new(Cell::new(0u64));
        let nav_deadline: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let timed_out_reported=Rc::new(Cell::new(false));
        let deadline_nav=nav_deadline.clone();let timeout_nav=timed_out_reported.clone();
        let document_nav=document.clone();let connected_nav=connected.clone();let flight_nav=in_flight.clone();let nav_tx=event_tx.clone();
        let nav_origin = expected_origin.clone();
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let raw = property(|p| a.Uri(p))?;
                    let ok = url::Url::parse(&raw)
                        .is_ok_and(|u| u.origin().ascii_serialization() == nav_origin);
                    if !ok {
                        a.SetCancel(true)?;
                        let mut user = BOOL(0);
                        a.IsUserInitiated(&mut user)?;
                        if user.as_bool() {
                            open_external_https_url(&raw);
                        }
                    } else {
                        document_nav.set(document_nav.get().wrapping_add(1));
                        connected_nav.set(false);flight_nav.set(0);
                        timeout_nav.set(false);deadline_nav.set(Some(Instant::now()+Duration::from_millis(EXPERIENCE_HANDSHAKE_TIMEOUT_MS)));
                        let _=nav_tx.send(WebViewHostEvent::Connecting);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                    let raw = property(|p| a.Uri(p))?;
                    let mut user = BOOL(0);
                    a.IsUserInitiated(&mut user)?;
                    if user.as_bool() {
                        open_external_https_url(&raw);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        let nav_deadline_cb = nav_deadline.clone();
        let connected_cb = connected.clone();
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                if !connected_cb.get() {
                    nav_deadline_cb.set(Some(
                        Instant::now() + Duration::from_millis(EXPERIENCE_HANDSHAKE_TIMEOUT_MS),
                    ));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let close_requested = Rc::new(Cell::new(false));
        let close_cb = close_requested.clone();
        web.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                close_cb.set(true);
                Ok(())
            })),
            &mut token,
        )?;

        let err_tx = event_tx.clone();
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let mut kind=COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
                if let Some(args)=args {args.ProcessFailedKind(&mut kind)?;}
                tracing::warn!(process_kind=kind.0,"HTML WebView2 process failure");
                // Chromium restarts its GPU process. An unresponsive renderer may
                // resume; hiding the controller here prevents that recovery.
                if kind==COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED || kind==COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
                    return Ok(());
                }
                let _ = err_tx.send(WebViewHostEvent::Error(
                    active_locale()
                        .l(
                            "WebView2 渲染进程异常退出，可重试连接",
                            "WebView2 renderer process exited unexpectedly; retry connecting",
                        )
                        .to_string()+&format!(" ({})",kind.0),
                ));
                Ok(())
            })),
            &mut token,
        )?;

        let in_flight_msg = in_flight.clone();
        let document_msg = document.clone();
        let msg_origin = expected_origin.clone();
        let msg_tx = event_tx.clone();
        let connected_msg = connected.clone();
        let expected_bridge_ver = spec.bridge_version;
        let granted_perms = spec.permissions.clone();
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |sender, args| {
                let Some(a) = args else {
                    return Ok(());
                };
                let src = property(|p| a.Source(p))?;
                if url::Url::parse(&src)
                    .ok()
                    .map(|u| u.origin().ascii_serialization())
                    .as_deref()
                    != Some(msg_origin.as_str())
                {
                    return Ok(());
                }
                let raw_json = property(|p| a.WebMessageAsJson(p))?;
                let Ok(val) = serde_json::from_str::<Value>(&raw_json) else {
                    return Ok(());
                };
                let kind = val.get("kind").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "ready" => {
                        let guest_ver = match parse_guest_bridge_version(&val) {
                            Ok(v) => v,
                            Err(msg) => {
                                let _ = msg_tx.send(WebViewHostEvent::Error(msg.into()));
                                return Ok(());
                            }
                        };
                        if guest_ver != expected_bridge_ver {
                            let _ = msg_tx.send(WebViewHostEvent::Error(
                                active_locale()
                                    .l(
                                        "界面桥接版本不匹配，请更新插件或宿主。",
                                        "Interface bridge version mismatch; please update the plugin or host.",
                                    )
                                    .into(),
                            ));
                            return Ok(());
                        }
                        connected_msg.set(true);
                        if let Some(web_ref) = sender {
                            let payload = json!({
                                "type": "twilight-experience-connect",
                                "bridgeVersion": expected_bridge_ver
                            })
                            .to_string();
                            let _ = web_ref.PostWebMessageAsJson(&HSTRING::from(payload));
                        }
                        let _ = msg_tx.send(WebViewHostEvent::Connected {
                            bridge_version: expected_bridge_ver,
                        });
                    }
                    "tone" => {
                        let tone = if val.get("tone").and_then(Value::as_str) == Some("night") {
                            "night"
                        } else {
                            "day"
                        };
                        let _ = msg_tx.send(WebViewHostEvent::ToneChanged(tone.to_string()));
                    }
                    "rpc" => {
                        let Some(id) = val.get("id").and_then(Value::as_i64) else {
                            return Ok(());
                        };
                        let Some(method) = val.get("method").and_then(Value::as_str) else {
                            return Ok(());
                        };
                        if let Err(err) = authorize_bridge_request(
                            method,
                            raw_json.len(),
                            &granted_perms,
                            in_flight_msg.get(),
                        ) {
                            if let Some(web_ref) = sender {
                                let reply = json!({
                                    "kind": "rpc-reply",
                                    "id": id,
                                    "error": err.message,
                                })
                                .to_string();
                                let _ = web_ref.PostWebMessageAsJson(&HSTRING::from(reply));
                            }
                            return Ok(());
                        }
                        in_flight_msg.set(in_flight_msg.get().saturating_add(1));
                        let args_val = val
                            .get("args")
                            .filter(|v| v.is_object())
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        let _ = msg_tx.send(WebViewHostEvent::RpcRequest {
                            document:document_msg.get(),
                            id,
                            method: method.to_string(),
                            args: args_val,
                        });
                    }
                    _ => {}
                }
                Ok(())
            })),
            &mut token,
        )?;

        let shim_slot = Rc::new(RefCell::new(None));
        let shim_tx = shim_slot.clone();
        let shim = build_bridge_bootstrap_script(&expected_origin);
        web.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(shim.as_str()),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                move |ok, _| {
                    *shim_tx.borrow_mut() = Some(ok);
                    Ok(())
                },
            )),
        )?;
        wait_com_slot(hwnd, &shim_slot, &shutdown)?;

        let mut bounds = RECT::default();
        GetClientRect(hwnd, &mut bounds)?;
        controller.0.SetBounds(bounds)?;
        controller.0.SetIsVisible(true)?;
        web.Navigate(&HSTRING::from(entry_url.as_str()))?;
        if let Some(p) = embedded {
            place_experience(hwnd, &controller.0, p)?;
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
        }

        loop {
            if shutdown.load(Ordering::Acquire)
                || close_requested.get()
                || !IsWindow(Some(hwnd)).as_bool()
                || embedded.is_some_and(|p| !IsWindow(Some(HWND(p.parent as *mut _))).as_bool())
            {
                break;
            }
            if !pump_sta_messages() {
                break;
            }
            let mut b = RECT::default();
            if embedded.is_none() && GetClientRect(hwnd, &mut b).is_ok() && b != bounds {
                let _ = controller.0.SetBounds(b);
                bounds = b;
            }
            if !connected.get()
                && !timed_out_reported.get()
                && let Some(deadline) = nav_deadline.get()
                && Instant::now() >= deadline
            {
                timed_out_reported.set(true);
                let _ = event_tx.send(WebViewHostEvent::Error(
                    active_locale()
                        .l(
                            "界面未能连接。可以返回 Twilight Echo 后重试。",
                            "Failed to connect to the interface. Return to Twilight Echo and try again.",
                        )
                        .into(),
                ));
            }
            loop {
                match cmd_rx.try_recv() {
                    Ok(WebViewHostCommand::FocusFromTab{backward}) => {
                        let _=controller.0.MoveFocus(if backward{COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS}else{COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT});
                    }
                    #[cfg(feature="visual-tests")]
                    Ok(WebViewHostCommand::EvaluateForTest{script,reply}) => {
                        let failed=reply.clone();
                        if let Err(e)=web.ExecuteScript(&HSTRING::from(script),Some(&ExecuteScriptCompletedHandler::create(Box::new(move|result,json|{
                            let value=result.map_err(|e|e.to_string()).and_then(|_|serde_json::from_str(&json).map_err(|e|e.to_string()));
                            let _=reply.send(value);Ok(())
                        })))) {let _=failed.send(Err(e.to_string()));}
                    }
                    #[cfg(feature="visual-tests")]
                    Ok(WebViewHostCommand::CaptureForTest{reply}) => {
                        let stream=create_mem_stream(&[])?;let copy=stream.clone();let failed=reply.clone();
                        if let Err(e)=web.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,&stream,&CapturePreviewCompletedHandler::create(Box::new(move|result|{
                            let value=result.map_err(|e|e.to_string()).and_then(|_|read_istream_all(&copy).map_err(|e|e.to_string()));
                            let _=reply.send(value);Ok(())
                        }))) {let _=failed.send(Err(e.to_string()));}
                    }
                    Ok(WebViewHostCommand::Place(p)) => {
                        if embedded.is_some_and(|old| old.parent == p.parent) {
                            place_experience(hwnd, &controller.0, p)?;
                            embedded = Some(p);
                        }
                    }
                    Ok(WebViewHostCommand::PushEvent { event, mut value }) => {
                        if connected.get() {
                            if matches!(event.as_str(),"player"|"library"|"queue"){map_cover_urls(&mut value,&expected_origin);}
                            let msg = json!({
                                "kind": "event",
                                "event": event,
                                "value": value,
                            })
                            .to_string();
                            let _ = web.PostWebMessageAsJson(&HSTRING::from(msg));
                        }
                    }
                    Ok(WebViewHostCommand::ReplyRpc { document:reply_document, id, value, error }) => {
                        if reply_document!=document.get(){continue;}
                        in_flight.set(in_flight.get().saturating_sub(1));
                        let msg = if let Some(err) = error {
                            json!({ "kind": "rpc-reply", "id": id, "error": err })
                        } else {
                            json!({
                                "kind": "rpc-reply",
                                "id": id,
                                "value": value.unwrap_or(Value::Null),
                            })
                        }
                        .to_string();
                        let _ = web.PostWebMessageAsJson(&HSTRING::from(msg));
                    }
                    Ok(WebViewHostCommand::SetTitle(title)) => {
                        let _ = SetWindowTextW(hwnd, &HSTRING::from(title.as_str()));
                    }
                    Ok(WebViewHostCommand::Focus) => {
                        if embedded.is_none() {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                            let _ = SetForegroundWindow(hwnd);
                        }
                        let _ = controller.0.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                    Ok(WebViewHostCommand::Reload) => {
                        connected.set(false);
                        timed_out_reported.set(false);
                        nav_deadline.set(None);
                        let _ = web.Reload();
                    }
                    Ok(WebViewHostCommand::Close) => {
                        shutdown.store(true, Ordering::Release);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        shutdown.store(true, Ordering::Release);
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

struct ExperienceDpiGuard(Option<windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT>);
impl ExperienceDpiGuard {
    fn new(parent:Option<HWND>)->Self {
        use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext,SetThreadDpiAwarenessContext};
        Self(parent.map(|p|unsafe{SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(p))}))
    }
}
impl Drop for ExperienceDpiGuard {fn drop(&mut self){if let Some(previous)=self.0 {unsafe{windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(previous);}}}}

fn place_experience(hwnd: HWND, controller: &ICoreWebView2Controller, placement: ExperiencePlacement) -> Win32Result<()> {
    let [x,y,width,height] = placement.bounds;
    let [cx,cy,cw,ch] = placement.clip;
    let visible = placement.visible && width>0 && height>0 && cw>0 && ch>0;
    unsafe {
        SetWindowPos(hwnd, None, cx, cy, cw.max(1), ch.max(1), SWP_NOACTIVATE | SWP_NOZORDER)?;
        controller.SetBounds(RECT {left:x-cx,top:y-cy,right:x-cx+width.max(1),bottom:y-cy+height.max(1)})?;
        controller.SetIsVisible(visible)?;
        let _ = ShowWindow(hwnd, if visible {SW_SHOWNOACTIVATE} else {SW_HIDE});
    }
    Ok(())
}

// ============================================================================
// Wallpaper Engine Web/Scene Sandboxed WebView2 Host
// ============================================================================

pub fn spawn_wallpaper_webview(
    spec: WallpaperWebViewSpec,
) -> Win32Result<WallpaperWebViewHandle> {
    if !is_webview2_available() {
        return Err(Win32Error::InvalidState(
            active_locale()
                .l("WebView2 运行时不可用", "WebView2 Runtime is unavailable")
                .into(),
        ));
    }
    if !validate_wallpaper_navigation(&spec.policy, &spec.url) {
        return Err(Win32Error::InvalidArgument(format!(
            "wallpaper URL `{}` rejected by sandbox policy",
            spec.url
        )));
    }
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_bg = shutdown.clone();

    let join = std::thread::Builder::new()
        .name("TwilightWallpaperWebView".into())
        .spawn(move || {
            let res = run_wallpaper_webview_sta(spec, cmd_rx, event_tx.clone(), shutdown_bg);
            if let Err(err) = res {
                let _ = event_tx.send(WallpaperWebViewEvent::Error(err.to_string()));
            }
            let _ = event_tx.send(WallpaperWebViewEvent::Closed);
        })
        .map_err(|e| Win32Error::Message(format!("spawn wallpaper WebView2 failed: {e}")))?;

    Ok(WallpaperWebViewHandle {
        cmd_tx,
        event_rx,
        shutdown,
        join: Some(join),
    })
}

fn read_istream_all(stream: &IStream) -> Win32Result<Vec<u8>> {
    unsafe {
        let mut new_pos = 0u64;
        stream.Seek(0, STREAM_SEEK_SET, Some(&mut new_pos))?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let size = (stat.cbSize as usize).min(32 * 1024 * 1024);
        let mut buf = vec![0u8; size];
        let mut read_total = 0usize;
        while read_total < size {
            let mut got = 0u32;
            let chunk = &mut buf[read_total..];
            let hr = stream.Read(
                chunk.as_mut_ptr().cast(),
                chunk.len().min(u32::MAX as usize) as u32,
                Some(&mut got),
            );
            if hr.is_err() || got == 0 {
                break;
            }
            read_total += got as usize;
        }
        buf.truncate(read_total);
        Ok(buf)
    }
}

fn apply_wallpaper_window_mode(
    hwnd: HWND,
    controller: &ICoreWebView2Controller,
    interactive: bool,
    visible: bool,
    parent_hwnd: Option<isize>,
    offscreen_size: (i32, i32),
    child_bounds: (i32, i32, i32, i32),
) {
    unsafe {
        if interactive && let Some(parent_raw) = parent_hwnd {
            let parent = HWND(parent_raw as *mut std::ffi::c_void);
            if IsWindow(Some(parent)).as_bool() {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                let new_style = (style & !WS_POPUP.0) | WS_CHILD.0;
                if new_style != style {
                    let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
                }
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let new_ex = ex & !(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0);
                if new_ex != ex {
                    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
                }
                let _ = SetParent(hwnd, Some(parent));
                let dpi = GetDpiForWindow(parent);
                let (cx, cy, cw, ch) = scale_logical_bounds_for_dpi(child_bounds, dpi);
                if let Ok(c)=controller.cast::<ICoreWebView2Controller3>(){let _=c.SetShouldDetectMonitorScaleChanges(false);let _=c.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);let _=c.SetRasterizationScale(dpi.max(96)as f64/96.);}
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    cx,
                    cy,
                    cw,
                    ch,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                let _ = controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: cw,
                    bottom: ch,
                });
                let _ = controller.SetIsVisible(visible);
                return;
            }
        }
        // Offscreen hidden layered window so Chromium renders WebGL/HTML for CapturePreview
        // without occluding GPUI chrome or showing in Alt+Tab.
        let _ = SetParent(hwnd, None);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let new_style = (style & !WS_CHILD.0) | WS_POPUP.0;
        if new_style != style {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let new_ex = ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
        if new_ex != ex {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        let (ow, oh) = (offscreen_size.0.max(1), offscreen_size.1.max(1));
        let _ = SetWindowPos(
            hwnd,
            None,
            -32000,
            -32000,
            ow,
            oh,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if let Ok(c)=controller.cast::<ICoreWebView2Controller3>(){let _=c.SetShouldDetectMonitorScaleChanges(false);let _=c.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);let _=c.SetRasterizationScale(1.);}
        let _ = controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: ow,
            bottom: oh,
        });
        let _ = controller.SetIsVisible(true);
    }
}

fn wallpaper_page_script(layout:&ClampedWallpaperLayout,scene:bool,interactive:bool,props:&Value,paused:bool)->String{
    let mut css=layout.clone();if !interactive{css.scrim=0.;css.offset_x=0.;css.offset_y=0.;css.offset_z=0.;css.zoom=100.;}
    let base=build_wallpaper_layout_script(&css,scene);
    let data=serde_json::to_string(props).unwrap_or_else(|_|"{}".into());
    let fit=match layout.fit{WallpaperFit::Cover=>"cover",WallpaperFit::Contain=>"contain",WallpaperFit::Fill=>"stretch"};
    let exit_label = active_locale().l("退出交互", "Exit interactive");
    format!(r#"{base}
(()=>{{
const data={data},flat={{}},wire={{}};
for(const p of data.props||[])if(!['group','text'].includes(p.ptype)&&p.value!=null)flat[p.name]=p.value;
Object.assign(flat,data.overrides||{{}});for(const [k,value]of Object.entries(flat))wire[k]={{value}};
const preview=document.querySelector('img[data-twilight-preview]');if(preview)preview.style.objectFit='{fit}'==='stretch'?'fill':'{fit}';
try{{const sent=JSON.stringify(wire);if(window.__twilightAppliedProps!==sent){{window.wallpaperPropertyListener?.applyUserProperties?.(wire);window.dispatchEvent(new CustomEvent('te-wallpaper-properties',{{detail:wire}}));window.__wp?.updateWebProps?.(wire);window.__twilightAppliedProps=sent;}}window.__wp?.setFit?.('{fit}');}}catch(e){{}}
if({paused}){{window.__wp?.pause?.();for(const m of document.querySelectorAll('video,audio'))m.pause();}}else{{window.__wp?.resume?.();for(const m of document.querySelectorAll('video')){{m.muted=true;m.play().catch(()=>{{}});}}}}
let exit=document.getElementById('__twilight_we_exit');
if({interactive}&&!exit){{exit=document.createElement('button');exit.id='__twilight_we_exit';exit.textContent='{exit_label}';exit.style.cssText='all:initial;box-sizing:border-box;display:block;position:fixed;left:auto;bottom:auto;transform:none;right:16px;top:16px;z-index:2147483647;border:1px solid #ffffff55;border-radius:9px;padding:9px 16px;color:white;background:#181818e8;font:14px sans-serif;cursor:pointer';exit.onclick=()=>window.chrome?.webview?.postMessage('twilight-wallpaper-exit');document.documentElement.append(exit);}}
if(!{interactive})exit?.remove();
}})();"#)
}

fn run_wallpaper_webview_sta(
    spec: WallpaperWebViewSpec,
    cmd_rx: Receiver<WallpaperWebViewCommand>,
    event_tx: Sender<WallpaperWebViewEvent>,
    shutdown: Arc<AtomicBool>,
) -> Win32Result<()> {
    let _com = ComApartmentGuard::init_sta()?;
    let profile_dir = tempfile::Builder::new()
        .prefix("twilight-we-wv2-")
        .tempdir()?;

    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = w!("TwilightWallpaperWebView");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wnd_proc_default),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        let (off_w, off_h) = resolve_wallpaper_offscreen_size(
            spec.width,
            spec.height,
            spec.policy.kind_scene,
            (1280, 720),
        );
        let frame = FrameWindow(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            class,
            w!("Twilight Wallpaper Host"),
            WS_POPUP,
            -32000,
            -32000,
            off_w,
            off_h,
            None,
            None,
            Some(instance),
            None,
        )?);
        let hwnd = frame.0;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);

        let env_slot = Rc::new(RefCell::new(None));
        let env_tx = env_slot.clone();
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(profile_dir.path().as_os_str()),
            None,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |ok, env| {
                *env_tx.borrow_mut() =
                    Some(ok.and_then(|()| env.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let env: ICoreWebView2Environment10 = wait_com_slot(hwnd, &env_slot, &shutdown)?.cast()?;
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;

        let ctrl_slot = Rc::new(RefCell::new(None));
        let ctrl_tx = ctrl_slot.clone();
        env.CreateCoreWebView2ControllerWithOptions(
            hwnd,
            &options,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |ok, ctrl| {
                *ctrl_tx.borrow_mut() =
                    Some(ok.and_then(|()| ctrl.ok_or_else(windows::core::Error::empty)));
                Ok(())
            })),
        )?;
        let controller = BrowserController(wait_com_slot(hwnd, &ctrl_slot, &shutdown)?);
        let web = controller.0.CoreWebView2()?;

        configure_hardened_settings(&web, true)?;
        install_download_and_permission_guards(&web)?;

        if let Ok(web8) = web.cast::<ICoreWebView2_8>() {
            web8.SetIsMuted(spec.policy.muted)?;
        }

        let mut token = 0i64;
        if let Some(provider)=spec.resources.clone(){
            let origin=url::Url::parse(&spec.policy.allowed_origin)?.origin().ascii_serialization();
            web.AddWebResourceRequestedFilter(&HSTRING::from(format!("{origin}/*")),COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            let response_env:ICoreWebView2Environment=env.cast()?;
            web.add_WebResourceRequested(&WebResourceRequestedEventHandler::create(Box::new(move|_,args|{
                let Some(args)=args else{return Ok(())};let request=args.Request()?;
                let url=property(|p|request.Uri(p))?;let method=property(|p|request.Method(p))?;
                let range=request.Headers().ok().and_then(|h|property(|p|h.GetHeader(w!("Range"),p)).ok()).filter(|v|!v.is_empty());
                let result=provider(&url,&method,range.as_deref()).unwrap_or_else(|_|WallpaperResourceResponse{status:403,headers:vec![("Cache-Control".into(),"no-store".into())],body:vec![]});
                let stream=create_mem_stream(&result.body).map_err(|_|windows::core::Error::empty())?;
                let response=response_env.CreateWebResourceResponse(&stream,result.status as i32,w!("Wallpaper Resource"),&HSTRING::from(result.headers.iter().map(|(k,v)|format!("{k}: {v}\r\n")).collect::<String>()))?;
                args.SetResponse(&response)?;Ok(())
            })),&mut token)?;
        }
        let exit_tx=event_tx.clone();let exit_policy=spec.policy.clone();
        web.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move|_,args|{
            if let Some(args)=args{
                let source=property(|p|args.Source(p))?;let raw=property(|p|args.WebMessageAsJson(p))?;
                if validate_wallpaper_navigation(&exit_policy,&source)&&raw=="\"twilight-wallpaper-exit\"" {let _=exit_tx.send(WallpaperWebViewEvent::ExitInteraction);}
            }Ok(())
        })),&mut token)?;
        let nav_policy = spec.policy.clone();
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let raw = property(|p| a.Uri(p))?;
                    if !validate_wallpaper_navigation(&nav_policy, &raw) {
                        a.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let err_tx = event_tx.clone();
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                let _ = err_tx.send(WallpaperWebViewEvent::Error(
                    active_locale()
                        .l(
                            "壁纸 WebView2 渲染进程异常退出",
                            "Wallpaper WebView2 renderer process exited unexpectedly",
                        )
                        .into(),
                ));
                Ok(())
            })),
            &mut token,
        )?;

        let page_loaded = Rc::new(Cell::new(false));
        let loaded_cb = page_loaded.clone();
        let ready_tx = event_tx.clone();
        let mut cur_layout = spec.layout.clone();
        let mut cur_scene = spec.policy.kind_scene;
        let mut properties=spec.properties.clone();
        let init_script=Rc::new(RefCell::new(wallpaper_page_script(&cur_layout,cur_scene,spec.policy.interactive,&properties,false)));
        let init_script_cb=init_script.clone();
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |sender, _| {
                loaded_cb.set(true);
                if let Some(web_ref) = sender {
                    let s = init_script_cb.borrow().clone();
                    let _ = web_ref.ExecuteScript(&HSTRING::from(s.as_str()), None);
                }
                let _ = ready_tx.send(WallpaperWebViewEvent::Ready);
                Ok(())
            })),
            &mut token,
        )?;

        let mut interactive = spec.policy.interactive;
        let mut visible = true;
        let mut paused = false;
        let mut parent_hwnd = spec.parent_hwnd;
        let mut off_size = (off_w, off_h);
        let mut child_bounds = spec.child_bounds;

        apply_wallpaper_window_mode(
            hwnd,
            &controller.0,
            interactive,
            visible,
            parent_hwnd,
            off_size,
            child_bounds,
        );
        web.Navigate(&HSTRING::from(spec.url.as_str()))?;

        let capture_interval = Duration::from_millis(spec.capture_interval_ms.clamp(25, 250));
        let mut next_capture = Instant::now();
        let mut capture_once=true;
        let capture_in_flight = Rc::new(Cell::new(false));

        loop {
            if shutdown.load(Ordering::Acquire) || !IsWindow(Some(hwnd)).as_bool() {
                break;
            }
            if !pump_sta_messages() {
                break;
            }
            loop {
                match cmd_rx.try_recv() {
                    Ok(WallpaperWebViewCommand::Navigate(url)) => {
                        if validate_wallpaper_navigation(&spec.policy, &url) {
                            page_loaded.set(false);
                            let _ = web.Navigate(&HSTRING::from(url.as_str()));
                        }
                    }
                    Ok(WallpaperWebViewCommand::SetLayout { layout, kind_scene }) => {
                        cur_layout = layout;
                        cur_scene = kind_scene;
                        let s=wallpaper_page_script(&cur_layout,cur_scene,interactive,&properties,paused);
                        *init_script.borrow_mut()=s.clone();
                        let _=web.ExecuteScript(&HSTRING::from(s),None);capture_once=true;
                    }
                    Ok(WallpaperWebViewCommand::SetPaused(p)) => {
                        paused=p;
                        let js=wallpaper_page_script(&cur_layout,cur_scene,interactive,&properties,paused);
                        *init_script.borrow_mut()=js.clone();let _=web.ExecuteScript(&HSTRING::from(js),None);capture_once=true;
                    }
                    Ok(WallpaperWebViewCommand::SetProperties(next))=>{
                        properties=next;
                        let js=wallpaper_page_script(&cur_layout,cur_scene,interactive,&properties,paused);
                        *init_script.borrow_mut()=js.clone();let _=web.ExecuteScript(&HSTRING::from(js),None);capture_once=true;
                    }
                    Ok(WallpaperWebViewCommand::Inspect)=>{
                        let tx=event_tx.clone();
                        let _=web.ExecuteScript(w!("JSON.stringify({url:location.href,viewport:[innerWidth,innerHeight],state:window.__wp?.getState?.(),stats:window.__wpStats?.frame?.(),properties:window.__wp?.getProperties?.(),fallback:!!document.querySelector('.we-fallback'),background:getComputedStyle(document.body).backgroundColor,attributes:Object.fromEntries([...document.body.attributes].map(a=>[a.name,a.value])),exit:!!document.getElementById('__twilight_we_exit')})"),Some(&ExecuteScriptCompletedHandler::create(Box::new(move|ok,json|{if ok.is_ok(){if let Ok(Value::String(s))=serde_json::from_str::<Value>(&json){if let Ok(v)=serde_json::from_str::<Value>(&s){let _=tx.send(WallpaperWebViewEvent::Observed(v));}}}Ok(())}))));
                    }
                    #[cfg(debug_assertions)]
                    Ok(WallpaperWebViewCommand::ClickElement(id))=>{
                        let js=format!("document.getElementById({})?.click()",serde_json::to_string(&id).unwrap());let _=web.ExecuteScript(&HSTRING::from(js),None);capture_once=true;
                    }
                    Ok(WallpaperWebViewCommand::SetInteractive {
                        interactive: next_i,
                        parent_hwnd: next_parent,
                        bounds,
                    }) => {
                        let actual_i = next_i && !cur_scene;
                        interactive = actual_i;
                        parent_hwnd = next_parent;
                        child_bounds = bounds;
                        let js=wallpaper_page_script(&cur_layout,cur_scene,interactive,&properties,paused);
                        *init_script.borrow_mut()=js.clone();let _=web.ExecuteScript(&HSTRING::from(js),None);capture_once=true;
                        apply_wallpaper_window_mode(
                            hwnd,
                            &controller.0,
                            interactive,
                            visible,
                            parent_hwnd,
                            off_size,
                            child_bounds,
                        );
                    }
                    Ok(WallpaperWebViewCommand::SetBounds {
                        width,
                        height,
                        child_bounds: next_cb,
                    }) => {
                        let next_off =
                            resolve_wallpaper_offscreen_size(width, height, cur_scene, off_size);
                        let off_changed = next_off != off_size;
                        off_size = next_off;
                        child_bounds = next_cb;
                        if off_changed {
                            capture_once = true;
                        }
                        if interactive || off_changed {
                            apply_wallpaper_window_mode(
                                hwnd,
                                &controller.0,
                                interactive,
                                visible,
                                parent_hwnd,
                                off_size,
                                child_bounds,
                            );
                        }
                    }
                    Ok(WallpaperWebViewCommand::SetVisible(v)) => {
                        visible = v;
                        if interactive {
                            apply_wallpaper_window_mode(
                                hwnd,
                                &controller.0,
                                interactive,
                                visible,
                                parent_hwnd,
                                off_size,
                                child_bounds,
                            );
                        }
                    }
                    Ok(WallpaperWebViewCommand::Close) => {
                        shutdown.store(true, Ordering::Release);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        shutdown.store(true, Ordering::Release);
                        break;
                    }
                }
            }

            if visible
                && (!paused || capture_once)
                && page_loaded.get()
                && !capture_in_flight.get()
                && Instant::now() >= next_capture
            {
                capture_once=false;
                next_capture = Instant::now() + capture_interval;
                if let Ok(stream) = create_mem_stream(&[]) {
                    capture_in_flight.set(true);
                    let inflight_cb = capture_in_flight.clone();
                    let tx = event_tx.clone();
                    let cap_stream = stream.clone();
                    let w = off_size.0 as u32;
                    let h = off_size.1 as u32;
                    if web
                        .CapturePreview(
                            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                            &stream,
                            &CapturePreviewCompletedHandler::create(Box::new(move |ok| {
                                inflight_cb.set(false);
                                if ok.is_ok()
                                    && let Ok(png_bytes) = read_istream_all(&cap_stream)
                                    && !png_bytes.is_empty()
                                {
                                    let _ = tx.send(WallpaperWebViewEvent::FramePng {
                                        width: w,
                                        height: h,
                                        png_bytes,
                                    });
                                }
                                Ok(())
                            })),
                        )
                        .is_err()
                    {
                        capture_in_flight.set(false);
                    }
                }
            }
        }
    }
    Ok(())
}

// Keep unused imports clean across targets
#[allow(dead_code)]
fn _keep_hashset(_: HashSet<String>) {}
