//! Application navigation pages, AMLL PlayingMusic view, DSP Rack, and modal dialogs.

pub mod album_rating;
pub mod rhine;
pub mod artist_identity;
pub mod command_palette;
pub mod dialogs;
pub mod library_health;
pub mod local_pages;
pub mod home_signal;
pub(crate) mod home_text;
pub mod navigation_editor;
pub mod playing_music;
pub mod playlist_migration_dialog;
pub mod queue_workspace;

use gpui::{SharedString, px};
use twilight_core::CoreRuntimeInfo;
use twilight_shell::AppShellView;
use twilight_ui::ShellMetrics;

/// A single-line native label that honors the enclosing CSS letter spacing.
pub fn css_tracked_label(
    id: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> impl gpui::IntoElement {
    home_text::TrackedText::new(id, value)
        .css_tracking()
        .fractional_line_height()
}

/// A wrapping CSS label. The paragraph retains fractional line heights and
/// letter spacing even where the following sibling is transformed onto the GPU.
pub fn css_wrapping_label(id:impl Into<SharedString>,value:impl Into<SharedString>)->impl gpui::IntoElement {
    home_text::TrackedText::new(id,value).line_clamp(usize::MAX).css_clamp().css_tracking().fractional_line_height()
}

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

pub mod version_manager;
pub mod welcome;

mod aggregate_detail;

mod playlist_shelf;

mod manual_tools;

pub mod genre_workspace;

pub mod genre_browse;
pub mod music_focus;

mod view_session;
