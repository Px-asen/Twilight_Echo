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
pub mod discord;
pub mod error;
pub mod hotkeys;
pub mod smtc;
pub mod taskbar;
pub mod tray;
pub mod updater;
pub mod wallpaper_engine;
pub mod window_ops;

pub use error::{Win32Error, Win32Result};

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
