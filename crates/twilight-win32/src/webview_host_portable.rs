//! Browser host selection for Unix desktops: WebKitGTK in a helper process on Linux, `WKWebView`
//! on macOS. Both serve the same policy as WebView2 does on Windows.
use crate::error::Win32Result;
pub use crate::webview_protocol::*;
#[cfg(target_os = "macos")]
pub use crate::webview_macos::NativePage;
#[cfg(target_os = "linux")]
use crate::webview_linux as host;
#[cfg(target_os = "macos")]
use crate::webview_macos as host;

/// Whether this system can show embedded web content.
pub fn is_webview2_available() -> bool {
    host::available()
}
pub fn open_external_https_url(raw: &str) -> bool {
    validate_external_https_url(raw) && crate::window_ops::open_external_url(raw).is_ok()
}
/// The shell shows an interactive wallpaper itself, so the host needs no window to put it in.
pub fn find_current_thread_main_window() -> Option<isize> {
    None
}
pub fn spawn_isolated_experience_webview(spec: IsolatedWebViewSpec) -> Win32Result<IsolatedWebViewHandle> {
    host::experience(spec)
}
pub fn spawn_wallpaper_webview(spec: WallpaperWebViewSpec) -> Win32Result<WallpaperWebViewHandle> {
    host::wallpaper(spec)
}
