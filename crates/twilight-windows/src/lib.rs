//! Secondary companion windows (`desktop-lyrics`, `mini-player`, `tray-player`, `dynamic-island`).

use gpui::{Pixels, Size, px, size};
use twilight_core::CoreRuntimeInfo;
use twilight_ui::LiquidGlassProfile;
use twilight_win32::Win32IntegrationConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryWindowKind {
    DesktopLyrics,
    MiniPlayer,
    TrayPlayer,
    DynamicIsland,
}

impl SecondaryWindowKind {
    pub fn default_size(self) -> Size<Pixels> {
        match self {
            Self::DesktopLyrics => size(px(920.0), px(136.0)),
            Self::MiniPlayer => size(px(340.0), px(340.0)),
            Self::TrayPlayer => size(px(320.0), px(440.0)),
            Self::DynamicIsland => size(px(360.0), px(52.0)),
        }
    }

    pub fn glass_profile(self) -> LiquidGlassProfile {
        let _ = self;
        LiquidGlassProfile::default()
    }
}

pub fn default_companion_win32_config(runtime: &CoreRuntimeInfo) -> Win32IntegrationConfig {
    let _ = runtime.app_version;
    Win32IntegrationConfig {
        smtc_enabled: true,
        global_shortcuts_enabled: true,
        prevent_display_sleep_while_playing: true,
    }
}
