//! Windows OS integrations for Twilight Echo GPUI:
//! - AUMID & Start Menu `.lnk` identity (`app_identity`)
//! - Dedicated STA WinRT System Media Transport Controls (`smtc`)
//! - `ITaskbarList3` 4-button thumbnail toolbar (`taskbar`)
//! - `Shell_NotifyIconW` system tray & native context menu (`tray`)
//! - `RegisterHotKey` global hotkeys & HKCU `Run` auto-launch (`hotkeys`)
//! - DWM Acrylic, Desktop Lyrics click-through/taskbar band, Dynamic Island `SetWindowRgn`,
//!   PowerGuard execution state, and File Association extraction (`window_ops`)
//! - Discord Rich Presence named-pipe IPC client (`discord`)
//! - Wallpaper Engine `127.0.0.1:3100` HTTP bridge & safe condition AST (`wallpaper_engine`)
//! - GitHub Releases SHA-256 verified resumable self-updater (`updater`)
//! - Renderer-free Afterglow anchor window & lifecycle coordinator (`afterglow`)

#[cfg(windows)] pub mod afterglow;
#[cfg(windows)] pub mod app_identity;
#[cfg(windows)] pub mod audio_recovery;
#[cfg(windows)] pub mod crash_capture;
pub mod discord;
#[cfg(windows)] pub mod error;
#[cfg(windows)] pub mod hotkeys;
pub mod locale;
mod launch;
mod shortcuts;
mod tray_menu;
mod lyric_geometry;
mod island_transition;
mod media_state;
mod afterglow_state;
mod notification_request;
#[cfg(unix)]
#[path = "unix_notifications.rs"]
pub mod notifications;
#[cfg(unix)]
mod unix_launch;
#[cfg(unix)]
#[path = "unix_tray.rs"]
pub mod tray;
#[cfg(unix)]
#[path = "unix_shortcuts.rs"]
pub mod hotkeys;
#[cfg(unix)]
#[path = "unix_media.rs"]
pub mod smtc;
#[cfg(windows)] pub mod notifications;
#[cfg(windows)] pub mod provider_sign_in;
#[cfg(windows)] pub mod smtc;
#[cfg(windows)] pub mod taskbar;
#[cfg(windows)] pub mod tray;
pub mod updater;
pub mod wallpaper_engine;
mod sign_in_policy;
mod webview_protocol;
#[cfg(any(target_os = "linux", target_os = "macos"))] mod webview_page;
#[cfg(target_os = "linux")] mod webview_linux;
#[cfg(target_os = "linux")] pub mod remote_view;
#[cfg(target_os = "macos")] mod webview_macos;
#[cfg(unix)]
#[path = "provider_sign_in_unix.rs"]
pub mod provider_sign_in;
#[cfg(windows)] pub mod webview_host;
#[cfg(unix)]
#[path = "webview_host_portable.rs"]
pub mod webview_host;
#[cfg(windows)] pub mod window_ops;
#[cfg(not(windows))] mod portable;
#[cfg(not(windows))] pub use portable::*;

#[cfg(windows)] pub use error::{Win32Error, Win32Result};
pub use locale::Win32Locale;

#[cfg(windows)] use windows::Win32::Foundation::HWND;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Win32IntegrationConfig {
    pub smtc_enabled: bool,
    pub global_shortcuts_enabled: bool,
    pub prevent_display_sleep_while_playing: bool,
}

#[cfg(windows)]
pub fn is_non_null_hwnd(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
}
#[cfg(not(windows))]
pub fn is_non_null_hwnd<T>(_: T) -> bool { false }

/// Posts a JSON telemetry batch to `url` with the given timeout using `reqwest`.
pub async fn telemetry_http_post(
    url: &str,
    json_body: &str,
    timeout: std::time::Duration,
) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .body(json_body.to_owned())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", response.status().as_u16()))
    }
}
