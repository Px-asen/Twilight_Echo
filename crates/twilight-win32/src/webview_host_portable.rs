//! Browser host selection for Unix desktops.
pub use crate::webview_protocol::*;
use crate::error::{Win32Error, Win32Result};
use crate::locale::active_locale;
pub fn is_webview2_available() -> bool { false }
pub fn open_external_https_url(raw: &str) -> bool { validate_external_https_url(raw) && crate::window_ops::open_external_url(raw).is_ok() }
pub fn find_current_thread_main_window() -> Option<isize> { None }
pub fn spawn_isolated_experience_webview(_spec: IsolatedWebViewSpec) -> Win32Result<IsolatedWebViewHandle> { Err(Win32Error::InvalidState(active_locale().l("当前平台没有可用的原生 WebView", "No native WebView backend is available on this platform").into())) }
pub fn spawn_wallpaper_webview(_spec: WallpaperWebViewSpec) -> Win32Result<WallpaperWebViewHandle> { Err(Win32Error::InvalidState(active_locale().l("当前平台没有可用的原生 WebView", "No native WebView backend is available on this platform").into())) }
