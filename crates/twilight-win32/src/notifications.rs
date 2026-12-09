//! Windows native toast notifications via WinRT `ToastNotificationManager`
//! (`Windows.UI.Notifications` + `Windows.Data.Xml.Dom`) with optional tray balloon fallback.

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows_core::HSTRING;

use crate::app_identity::WINDOWS_APP_USER_MODEL_ID;
use crate::error::{Win32Error, Win32Result};
use crate::tray::SystemTrayHost;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastNotificationRequest {
    pub title: String,
    pub body: String,
    pub silent: bool,
    pub app_id: Option<String>,
}

impl ToastNotificationRequest {
    pub fn new(title: impl Into<String>, body: impl Into<String>, silent: bool) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            silent,
            app_id: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastDeliveryMethod {
    WinRtToast,
    TrayBalloonFallback,
}

/// Returns `true` if `ch` is a legal XML 1.0 character (`#x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF]`).
fn is_valid_xml_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

/// Escapes XML special characters and strips invalid XML 1.0 characters (C0 controls and non-characters).
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if is_valid_xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// Builds a `ToastGeneric` WinRT toast XML payload.
pub fn build_toast_xml(req: &ToastNotificationRequest) -> String {
    let title = escape_xml(&req.title);
    let body = escape_xml(&req.body);
    let audio = if req.silent {
        r#"<audio silent="true"/>"#
    } else {
        ""
    };
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual>{audio}</toast>"#
    )
}

struct WinRtInitGuard {
    should_uninit: bool,
}

impl WinRtInitGuard {
    fn init() -> Win32Result<Self> {
        match unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
            Ok(()) => Ok(Self {
                should_uninit: true,
            }),
            Err(e) if e.code() == RPC_E_CHANGED_MODE => Ok(Self {
                should_uninit: false,
            }),
            Err(e) => Err(Win32Error::Windows(e)),
        }
    }
}

impl Drop for WinRtInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                RoUninitialize();
            }
        }
    }
}

/// Displays a native Windows Toast notification via WinRT `ToastNotificationManager`.
pub fn show_toast(req: &ToastNotificationRequest) -> Win32Result<ToastDeliveryMethod> {
    let _winrt = WinRtInitGuard::init()?;
    let xml = build_toast_xml(req);
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    let aumid = req
        .app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(WINDOWS_APP_USER_MODEL_ID);
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))?;
    notifier.Show(&toast)?;
    Ok(ToastDeliveryMethod::WinRtToast)
}

/// Attempts native WinRT toast delivery and falls back to `Shell_NotifyIconW` (`NIF_INFO`)
/// if WinRT toast creation/display fails (for example in unpackaged or headless sessions).
pub fn show_toast_with_tray_fallback(
    req: &ToastNotificationRequest,
    tray: Option<&SystemTrayHost>,
) -> Win32Result<ToastDeliveryMethod> {
    match show_toast(req) {
        Ok(method) => Ok(method),
        Err(err) => {
            if let Some(tray_host) = tray
                && tray_host.show_balloon(&req.title, &req.body, req.silent)
            {
                return Ok(ToastDeliveryMethod::TrayBalloonFallback);
            }
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_xml_and_builds_silent_and_audible_toast_payloads() {
        assert_eq!(
            escape_xml("A & B <C> \"D\" 'E'\x01"),
            "A &amp; B &lt;C&gt; &quot;D&quot; &apos;E&apos;"
        );

        let silent_req = ToastNotificationRequest::new(
            "暂时无法进入余晖模式",
            "恢复快捷键 <Ctrl+Shift+E> & 备用均被占用",
            true,
        );
        let xml = build_toast_xml(&silent_req);
        assert!(xml.contains("<binding template=\"ToastGeneric\">"));
        assert!(xml.contains("&lt;Ctrl+Shift+E&gt; &amp; 备用均被占用"));
        assert!(xml.contains(r#"<audio silent="true"/>"#));

        let loud_req = ToastNotificationRequest::new("下载完成", "Track \"1\"", false);
        let loud_xml = build_toast_xml(&loud_req);
        assert!(!loud_xml.contains("<audio"));
        assert!(loud_xml.contains("Track &quot;1&quot;"));
    }

    #[test]
    fn xml_document_loads_generated_toast_xml_and_handles_toast_smoke() {
        let _guard = WinRtInitGuard::init().expect("WinRT init");
        let req = ToastNotificationRequest::new("Twilight Echo", "Smoke test & <ok>", true);
        let xml = build_toast_xml(&req);
        let doc = XmlDocument::new().expect("XmlDocument::new");
        doc.LoadXml(&HSTRING::from(xml))
            .expect("XmlDocument::LoadXml must parse generated toast XML");

        // In headless/unpackaged test environments, CreateToastNotifierWithId/Show may succeed
        // or return a WinRT error if AUMID shortcut is absent; either way it must not panic.
        let _ = show_toast(&req);
    }

    #[test]
    fn escape_xml_strips_xml_10_illegal_non_characters_and_parses_in_xmldocument() {
        let _guard = WinRtInitGuard::init().expect("WinRT init");
        assert_eq!(escape_xml("Track \u{FFFE}\u{FFFF}"), "Track ");
        assert_eq!(escape_xml("A\x00\x0B\x0C\x1FB\t\n\r\u{FFFE}C"), "AB\t\n\rC");

        let req = ToastNotificationRequest::new(
            "Track \u{FFFE}\u{FFFF}",
            "Artist \u{FFFE} & <Album>\u{FFFF}",
            true,
        );
        let xml = build_toast_xml(&req);
        let doc = XmlDocument::new().expect("XmlDocument::new");
        doc.LoadXml(&HSTRING::from(xml))
            .expect("XmlDocument::LoadXml must accept toast XML after stripping non-characters");
    }
}
