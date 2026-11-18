//! Windows OS integrations (SMTC media transport, tray icon, taskbar thumbbar, global hotkeys,
//! click-through desktop lyrics HWND styles, power execution state, and file associations).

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
