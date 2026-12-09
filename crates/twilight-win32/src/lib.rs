//! Windows OS integrations for Twilight Echo GPUI:
//! - AUMID & Start Menu `.lnk` identity (`app_identity`)
//! - Dedicated STA WinRT System Media Transport Controls (`smtc`)
//! - `ITaskbarList3` 4-button thumbnail toolbar (`taskbar`)
//! - `Shell_NotifyIconW` system tray & native context menu + `TrayPlayer` bounds (`tray`)
//! - `RegisterHotKey` global hotkeys & HKCU `Run` auto-launch (`hotkeys`)
//! - DWM Acrylic, Desktop Lyrics click-through/taskbar band, Dynamic Island `SetWindowRgn`,
//!   PowerGuard execution state, and File Association extraction (`window_ops`)
//! - Discord Rich Presence named-pipe IPC client (`discord`)
//! - Wallpaper Engine `127.0.0.1:3100` HTTP bridge & safe condition AST (`wallpaper_engine`)
//! - GitHub Releases SHA-256 verified resumable self-updater (`updater`)
//! - Renderer-free Afterglow anchor window & lifecycle coordinator (`afterglow`)

pub mod afterglow;
pub mod app_identity;
pub mod audio_recovery;
pub mod crash_capture;
pub mod discord;
pub mod error;
pub mod hotkeys;
pub mod locale;
pub mod notifications;
pub mod provider_sign_in;
pub mod smtc;
pub mod taskbar;
pub mod tray;
pub mod updater;
pub mod wallpaper_engine;
pub mod webview_host;
pub mod window_ops;

pub use error::{Win32Error, Win32Result};
pub use locale::Win32Locale;

use windows::Win32::Foundation::HWND;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Win32IntegrationConfig {
    pub smtc_enabled: bool,
    pub global_shortcuts_enabled: bool,
    pub prevent_display_sleep_while_playing: bool,
}

pub fn is_non_null_hwnd(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
}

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
