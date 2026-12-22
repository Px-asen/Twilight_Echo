//! Official provider authorization in a private WebKit window, never the user's browser profile.
use crate::{locale::Win32Locale, sign_in_policy::*};
use tokio::sync::oneshot::Receiver;

#[cfg(target_os = "linux")]
use crate::webview_linux as host;
#[cfg(target_os = "macos")]
use crate::webview_macos as host;

type SignIn = std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>>;

pub fn available() -> bool {
    host::available()
}
pub fn open(cancel: Receiver<()>) -> SignIn {
    open_for_locale(cancel, crate::locale::active_locale())
}
pub fn open_for_locale(cancel: Receiver<()>, locale: Win32Locale) -> SignIn {
    open_with(cancel, if locale.is_en() { &NCM_SPEC_EN } else { &NCM_SPEC })
}
pub fn open_qqmusic(cancel: Receiver<()>) -> SignIn {
    open_qqmusic_for_locale(cancel, crate::locale::active_locale())
}
pub fn open_qqmusic_for_locale(cancel: Receiver<()>, locale: Win32Locale) -> SignIn {
    open_with(cancel, if locale.is_en() { &QQ_SPEC_EN } else { &QQ_SPEC })
}
fn open_with(cancel: Receiver<()>, spec: &'static SignInSpec) -> SignIn {
    Box::pin(async move {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("Twilight provider sign-in".into())
            .spawn(move || {
                let _ = tx.send(host::sign_in(cancel, spec, None));
            })
            .map_err(|e| e.to_string())?;
        rx.await.map_err(|_| spec.cancel_msg.to_owned())?
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn a_private_window_reads_its_own_session_without_opening_the_official_site() {
        if !available() {
            assert!(std::env::var_os("TWILIGHT_REQUIRE_WEBVIEW").is_none(), "the embedded browser is required here");
            return;
        }
        let (_keep, rx) = tokio::sync::oneshot::channel();
        let fixture = Some(("MUSIC_U", ".music.163.com", "disposable-fixture"));
        assert_eq!(host::sign_in(rx, &NCM_SPEC, fixture).unwrap(), "MUSIC_U=disposable-fixture");
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let _ = tx.send(());
        });
        let other = Some(("MUSIC_U", ".example.com", "someone-else"));
        assert_eq!(host::sign_in(rx, &NCM_SPEC, other).unwrap_err(), CANCEL);
    }
}
