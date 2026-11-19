//! Deterministic 32-scene `--screenshot-tour` state machine and CLI specification.

use std::path::PathBuf;

/// Capture window target for a tour scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourCaptureTarget {
    MainWindow,
    MiniPlayerWindow,
    DesktopLyricsWindow,
    DynamicIslandWindow,
}

/// Canonical 32 visual verification scenes matching Electron reference parity captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourSceneId {
    HomeDark,
    HomeLight,
    HomeSidebarOpen,
    SongListTable,
    AlbumsGrid,
    Artists,
    PlayingMusicLyrics,
    HifiDrawer,
    QueueDrawer,
    DspRack,
    Equalizer,
    AppearanceAdjust,
    ThemeStudio,
    ThemeWorkshop,
    Settings,
    Plugins,
    StreamingHome,
    NetworkSources,
    RadioPodcast,
    Zones,
    Analytics,
    PresetAurora,
    PresetObsidian,
    PresetPaper,
    PresetNeon,
    PresetStudio,
    PresetZen,
    CommandPalette,
    ImportDialog,
    MiniPlayer,
    DesktopLyrics,
    DynamicIsland,
}

/// Static descriptor pairing scene enum, output filename, and capture target window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TourSceneSpec {
    pub id: TourSceneId,
    pub filename: &'static str,
    pub target: TourCaptureTarget,
}

/// Complete ordered list of all 32 screenshot scenes (`01_home_dark.png` .. `32_dynamic_island.png`).
pub const TOUR_SCENES: &[TourSceneSpec] = &[
    TourSceneSpec {
        id: TourSceneId::HomeDark,
        filename: "01_home_dark.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::HomeLight,
        filename: "02_home_light.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::HomeSidebarOpen,
        filename: "03_home_sidebar_open.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::SongListTable,
        filename: "04_song_list_table.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::AlbumsGrid,
        filename: "05_albums_grid.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Artists,
        filename: "06_artists.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PlayingMusicLyrics,
        filename: "07_playing_music_lyrics.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::HifiDrawer,
        filename: "08_hifi_drawer.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::QueueDrawer,
        filename: "09_queue_drawer.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::DspRack,
        filename: "10_dsp_rack.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Equalizer,
        filename: "11_equalizer.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::AppearanceAdjust,
        filename: "12_appearance_adjust.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::ThemeStudio,
        filename: "13_theme_studio.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::ThemeWorkshop,
        filename: "14_theme_workshop.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Settings,
        filename: "15_settings.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Plugins,
        filename: "16_plugins.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::StreamingHome,
        filename: "17_streaming_home.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::NetworkSources,
        filename: "18_network_sources.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::RadioPodcast,
        filename: "19_radio_podcast.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Zones,
        filename: "20_zones.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::Analytics,
        filename: "21_analytics.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetAurora,
        filename: "22_preset_aurora.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetObsidian,
        filename: "23_preset_obsidian.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetPaper,
        filename: "24_preset_paper.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetNeon,
        filename: "25_preset_neon.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetStudio,
        filename: "26_preset_studio.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::PresetZen,
        filename: "27_preset_zen.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::CommandPalette,
        filename: "28_command_palette.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::ImportDialog,
        filename: "29_import_dialog.png",
        target: TourCaptureTarget::MainWindow,
    },
    TourSceneSpec {
        id: TourSceneId::MiniPlayer,
        filename: "30_mini_player.png",
        target: TourCaptureTarget::MiniPlayerWindow,
    },
    TourSceneSpec {
        id: TourSceneId::DesktopLyrics,
        filename: "31_desktop_lyrics.png",
        target: TourCaptureTarget::DesktopLyricsWindow,
    },
    TourSceneSpec {
        id: TourSceneId::DynamicIsland,
        filename: "32_dynamic_island.png",
        target: TourCaptureTarget::DynamicIslandWindow,
    },
];

/// Parsed launch mode from process arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppLaunchMode {
    InteractiveDesktop,
    ScreenshotTour { out_dir: PathBuf },
}

/// Parses `--screenshot-tour <out_dir>` (or `--screenshot-tour=<out_dir>`).
pub fn parse_launch_mode_from_args<I, S>(args: I) -> anyhow::Result<AppLaunchMode>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        if s == "--screenshot-tour" {
            let next = iter
                .next()
                .ok_or_else(|| anyhow::anyhow!("--screenshot-tour requires an output directory"))?;
            return Ok(AppLaunchMode::ScreenshotTour {
                out_dir: PathBuf::from(next.as_ref()),
            });
        }
        if let Some(val) = s.strip_prefix("--screenshot-tour=") {
            if val.trim().is_empty() {
                anyhow::bail!("--screenshot-tour= requires a non-empty output directory");
            }
            return Ok(AppLaunchMode::ScreenshotTour {
                out_dir: PathBuf::from(val),
            });
        }
    }
    Ok(AppLaunchMode::InteractiveDesktop)
}
