//! Secondary companion windows (`desktop-lyrics`, `mini-player`, `tray-player`, `dynamic-island`)
//! plus auxiliary native DSP plugin host (`DspEditorWindow`) and renderer-free Afterglow
//! lifecycle (`AfterglowCoordinator`).

pub mod apple_wave;
pub mod auxiliary;
pub mod common;
pub mod desktop_lyrics;
pub mod dynamic_island;
pub mod mini_player;
pub mod tray_player;

pub use auxiliary::{
    AfterglowCoordinator, AfterglowHooks, AfterglowSecondaryWindowMemory, AfterglowStatus,
    AttachedDspPluginInfo, DSP_EDITOR_WINDOW_NAME, DspEditorWindow,
};
pub use common::{
    ExperienceWindowTheme, LogicalRect, MiniPlayerCommand, MiniPlayerCommandCallback,
    MiniPlayerPlayMode, MiniPlayerStateSnapshot, MiniPlayerTrackSnapshot, RhineExperiencePalette,
    TrackQualitySummary,
};
pub use desktop_lyrics::{
    DEFAULT_DESKTOP_LYRICS_HEIGHT, DEFAULT_DESKTOP_LYRICS_WIDTH, DesktopLyricsCallbacks,
    DesktopLyricsClockSnapshot, DesktopLyricsDisplayMode, DesktopLyricsLine, DesktopLyricsPalette,
    DesktopLyricsPlacement, DesktopLyricsSession, DesktopLyricsSettingsV3, DesktopLyricsStatus,
    DesktopLyricsTextAlign, DesktopLyricsTrackSummary, DesktopLyricsTransportAction,
    DesktopLyricsTransportState, DesktopLyricsWindow, DesktopLyricsWord, DesktopLyricsWritingMode,
};
pub use dynamic_island::{
    DynamicIslandAccentSource, DynamicIslandAnchor, DynamicIslandAppearanceConfig,
    DynamicIslandBehaviorConfig, DynamicIslandCallbacks, DynamicIslandCollapsedContent,
    DynamicIslandCollapsedRect, DynamicIslandComponentsConfig, DynamicIslandConfig,
    DynamicIslandDisplayTarget, DynamicIslandExpandTrigger, DynamicIslandLayout,
    DynamicIslandLayoutConfig, DynamicIslandLyricLine, DynamicIslandLyricsPayload,
    DynamicIslandMotion, DynamicIslandOwnership, DynamicIslandVisibility, DynamicIslandWindow,
    HOST_DYNAMIC_ISLAND_OWNER, VISUALIZER_BAR_COUNT,
};
#[cfg(feature="visual-tests")] pub use mini_player::{EqualizerCaptureTime, MarqueeCaptureTime, MetaCaptureTime};
pub use mini_player::{
    CUSTOMIZER_MIN_HEIGHT, CUSTOMIZER_MIN_WIDTH, DEFAULT_MINI_PLAYER_HEIGHT,
    DEFAULT_MINI_PLAYER_STYLE_ID, DEFAULT_MINI_PLAYER_WIDTH, MINI_PLAYER_SIZE_PRESETS,
    MiniPlayerAccentMode, MiniPlayerAppearanceSettings, MiniPlayerBackgroundKind,
    MiniPlayerBackgroundSettings, MiniPlayerCallbacks, MiniPlayerCustomizerTab, MiniPlayerImageFit,
    MiniPlayerLayoutPreference, MiniPlayerResolvedLayout, MiniPlayerSettings, MiniPlayerSizePreset,
    MiniPlayerSizePresetId, MiniPlayerTextMode, MiniPlayerThemeProfile,
    MiniPlayerVisibilitySettings, MiniPlayerWindow, PORCELAIN_MINI_PLAYER_STYLE_ID,
    ResolvedMiniPlayerPalette,
};
pub use tray_player::{
    TRAY_FLYOUT_EDGE_GAP, TRAY_FLYOUT_HEIGHT, TRAY_FLYOUT_IDLE_UNLOAD_MS, TRAY_FLYOUT_WIDTH,
    TrayNavigationTarget, TrayPlayerCallbacks, TrayPlayerLifecycle, TrayPlayerWindow,
};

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
            Self::DesktopLyrics => size(
                px(DEFAULT_DESKTOP_LYRICS_WIDTH as f32),
                px(DEFAULT_DESKTOP_LYRICS_HEIGHT as f32),
            ),
            Self::MiniPlayer => size(
                px(DEFAULT_MINI_PLAYER_WIDTH as f32),
                px(DEFAULT_MINI_PLAYER_HEIGHT as f32),
            ),
            Self::TrayPlayer => size(px(TRAY_FLYOUT_WIDTH as f32), px(TRAY_FLYOUT_HEIGHT as f32)),
            Self::DynamicIsland => size(px(372.0), px(176.0)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_m0_exports_and_default_companion_sizes() {
        let dl = SecondaryWindowKind::DesktopLyrics.default_size();
        let mp = SecondaryWindowKind::MiniPlayer.default_size();
        let tp = SecondaryWindowKind::TrayPlayer.default_size();
        let di = SecondaryWindowKind::DynamicIsland.default_size();
        assert_eq!((f32::from(dl.width), f32::from(dl.height)), (960.0, 196.0));
        assert_eq!((f32::from(mp.width), f32::from(mp.height)), (440.0, 184.0));
        assert_eq!((f32::from(tp.width), f32::from(tp.height)), (360.0, 176.0));
        assert_eq!((f32::from(di.width), f32::from(di.height)), (372.0, 176.0));

        let info = CoreRuntimeInfo {
            app_version: "0.1.0",
            audio_engine_version: "1.0.0",
        };
        let cfg = default_companion_win32_config(&info);
        assert!(cfg.smtc_enabled && cfg.global_shortcuts_enabled);
        let _ = SecondaryWindowKind::MiniPlayer.glass_profile();
    }
}
