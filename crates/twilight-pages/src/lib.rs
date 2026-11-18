//! Application navigation pages, AMLL PlayingMusic view, DSP Rack, and modal dialogs.

pub mod dialogs;
pub mod local_pages;
pub mod playing_music;

use gpui::{SharedString, px};
use twilight_core::CoreRuntimeInfo;
use twilight_shell::AppShellView;
use twilight_ui::ShellMetrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationRoute {
    #[default]
    Library,
    Playlists,
    Albums,
    Artists,
    PlayingMusic,
    DspRack,
    Plugins,
    ThemeStudio,
    Settings,
}

impl NavigationRoute {
    pub fn title(self) -> SharedString {
        match self {
            Self::Library => "Library".into(),
            Self::Playlists => "Playlists".into(),
            Self::Albums => "Albums".into(),
            Self::Artists => "Artists".into(),
            Self::PlayingMusic => "Now Playing".into(),
            Self::DspRack => "DSP Rack".into(),
            Self::Plugins => "Plugins".into(),
            Self::ThemeStudio => "Theme Studio".into(),
            Self::Settings => "Settings".into(),
        }
    }
}

pub fn build_default_shell(runtime: &CoreRuntimeInfo) -> AppShellView {
    let mut shell = AppShellView::new(runtime);
    shell.metrics = ShellMetrics {
        sidebar_width: px(240.0),
        ..ShellMetrics::default()
    };
    shell
}
