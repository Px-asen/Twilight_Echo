//! Deterministic rich seed state and procedural album artwork generation for
//! `--screenshot-tour`. Production uses the empty bundle and hydrates real services.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::Context;
use image::{ImageBuffer, Rgba};
use twilight_core::{
    HomePageMode, NavigationPageDefinition, PlaybackOrderMode, RecentScope,
    AppLocale, builtin_navigation_pages_for, pick,
};
use twilight_gpu_fx::MvDisplayMode;
use twilight_pages::dialogs::{DialogsViewModel, NoticeTaskItem, TrackTagEditorModel};
use twilight_pages::local_pages::{
    AlbumSummaryItem, ArtistProfileModel, GenreSummaryItem, LibraryDetailSection, LibraryTrackItem,
    ListeningAnalyticsModel, LocalPageRoute, LocalPagesViewModel, PlaylistCardItem,
    SongListDisplayMode,
};
use twilight_pages::playing_music::{
    AudioVisualizerSnapshot, LyricLineModel, LyricVoiceLane, LyricVoiceLayerModel, LyricWordItem,
    LyricsAppearanceSettings, PlayingMusicViewModel, VisualizerViewMode,
};
use twilight_shell::hub_pages::{
    CloudTransferTaskItem, InstalledPluginItem, LoginMethod, LoginPageModel,
    LoginProviderCardModel, MarketPluginItem, NetworkCacheStatus, NetworkSourcesPageModel,
    NetworkViewMode, PluginCategoryFilter, PluginIndexStatusBanner, PluginPageModel, PluginTab,
    PluginTrustTone, PodcastEpisodeItem, PodcastSubscriptionItem, QrLoginStatus,
    RadioBrowserResult, RadioPodcastPageModel, RadioPodcastTab, RemoteControlStatusModel,
    RhineArchiveTrack, RhineCreditPerson, RhineLabArchiveModel, RhineMatchStatus, RhineMediaKind,
    RhineTone, StreamingAlbumCard, StreamingArtistCard, StreamingDiscoveryCategory,
    StreamingPageModel, StreamingPlaylistCard, StreamingProviderOption, StreamingRecSection,
    StreamingSearchKind, StreamingTab, StreamingToplistCard, StreamingTrackItem,
    ZoneBridgeHostSettings, ZoneDeviceCard, ZoneKind, ZoneOutputTelemetry, ZonesPageModel,
};
use twilight_shell::view_model::{
    HifiPanelState, HifiPanelTab, HifiStatusChip, HifiStatusTone, NavigationPageEntry,
    PlayModeKind, QueueDrawerState, QueueRowViewModel, ShellPlaybackState,
};
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{
    AppearanceLayerScope, ComponentMaterialMode, ContrastGuardMode, ThemeMode, ThemeTone,
};
use twilight_ui::workspaces::{
    AppearancePartId, AppearanceWorkspaceModel, AppearanceWorkspaceTab, AudioWorkspaceTab,
    BridgeOutputModel, DspNodeKind, DspNodeView, DspOutputStageModel, DspSceneRuleSummary,
    DspSceneSummary, DspWorkspaceModel, EqMode, SettingsPageModel, SettingsQuickSetupModel,
    SettingsSectionKey, ThemePreviewSurface, ThemeStudioDomain, default_eq_bands_10,
};
use twilight_windows::common::{
    MiniPlayerPlayMode, MiniPlayerStateSnapshot, MiniPlayerTrackSnapshot,
};
use twilight_windows::desktop_lyrics::{
    DesktopLyricsClockSnapshot, DesktopLyricsLine, DesktopLyricsSession, DesktopLyricsStatus,
    DesktopLyricsTrackSummary, DesktopLyricsTransportState, DesktopLyricsWord,
};
use twilight_windows::dynamic_island::{DynamicIslandLyricLine, DynamicIslandLyricsPayload};

/// Active seed track index (`夜曲 (Twilight Nocturne)` by `周杰伦`, row #6).
pub const SEED_ACTIVE_TRACK_INDEX: usize = 5;

/// URIs pointing to generated lossless raster album covers for tour & demo tracks.
#[derive(Debug, Clone, Default)]
pub struct TourCoverAssets {
    pub blue_uri: String,
    pub cyan_uri: String,
    pub amber_uri: String,
    pub emerald_uri: String,
    pub purple_uri: String,
    pub crimson_uri: String,
}

impl TourCoverAssets {
    /// Generates 6 vibrant concentric-vinyl 256x256 artwork PNGs under `cover_dir`
    /// and returns embedded `data:image/png;base64,...` URIs.
    pub fn generate_in(cover_dir: &Path) -> anyhow::Result<Self> {
        Self::generate_with(cover_dir, |path| {
            let png_bytes = fs::read(path)
                .with_context(|| format!("failed to read generated cover {}", path.display()))?;
            Ok(format!("data:image/png;base64,{}", encode_base64(&png_bytes)))
        })
    }

    #[cfg(feature = "frame-metrics")]
    pub(crate) fn generate_files_in(cover_dir: &Path) -> anyhow::Result<Self> {
        Self::generate_with(&std::path::absolute(cover_dir)?, |path| Ok(path_to_file_uri(path)))
    }

    fn generate_with(
        cover_dir: &Path,
        uri: impl Fn(&Path) -> anyhow::Result<String>,
    ) -> anyhow::Result<Self> {
        fs::create_dir_all(cover_dir)
            .with_context(|| format!("failed to create cover dir {}", cover_dir.display()))?;

        let specs = [
            // Signature Twilight royal blue (夜曲 / 十一月的萧邦)
            (
                "cover_vinyl_blue_v2.png",
                [24, 58, 178],
                [56, 132, 246],
                [147, 197, 253],
            ),
            // Deep ocean cyan / teal
            (
                "cover_vinyl_cyan_v2.png",
                [12, 74, 110],
                [6, 182, 212],
                [165, 243, 252],
            ),
            // Warm studio amber / tangerine
            (
                "cover_vinyl_amber_v2.png",
                [146, 64, 14],
                [245, 158, 11],
                [253, 230, 138],
            ),
            // Forest emerald green
            (
                "cover_vinyl_emerald_v2.png",
                [6, 95, 70],
                [16, 185, 129],
                [167, 243, 208],
            ),
            // Velvet violet / magenta
            (
                "cover_vinyl_purple_v2.png",
                [76, 29, 149],
                [168, 85, 247],
                [233, 213, 255],
            ),
            // Ruby rose / crimson
            (
                "cover_vinyl_crimson_v2.png",
                [136, 19, 55],
                [244, 63, 94],
                [254, 205, 211],
            ),
        ];

        let mut uris = Vec::with_capacity(specs.len());
        for (file_name, c0, c1, accent) in specs {
            let path = cover_dir.join(file_name);
            if !path.is_file() {
                write_procedural_cover_png(&path, c0, c1, accent)?;
            }
            uris.push(uri(&path)?);
        }

        Ok(Self {
            blue_uri: uris[0].clone(),
            cyan_uri: uris[1].clone(),
            amber_uri: uris[2].clone(),
            emerald_uri: uris[3].clone(),
            purple_uri: uris[4].clone(),
            crimson_uri: uris[5].clone(),
        })
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn path_to_file_uri(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let normalized = if let Some(unc) = normalized.strip_prefix("//?/UNC/") {
        format!("//{unc}")
    } else {
        normalized
            .strip_prefix("//?/")
            .unwrap_or(&normalized)
            .to_owned()
    };
    let mut encoded = String::with_capacity(normalized.len());
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in normalized.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    if let Some(unc) = encoded.strip_prefix("//") {
        format!("file://{unc}")
    } else if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

#[cfg(test)]
mod file_uri_tests {
    use super::*;

    #[cfg(feature = "frame-metrics")]
    #[test]
    fn motion_tour_uses_the_same_artwork_for_both_sources() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let covers = dir.path().join("covers #1");
        let files = build_seeded_state_bundle(&TourCoverAssets::generate_files_in(&covers)?);
        let embedded = build_seeded_state_bundle(&TourCoverAssets::generate_in(&covers)?);
        let mut artwork = std::collections::BTreeMap::new();
        for entry in fs::read_dir(covers)? {
            let path = entry?.path();
            artwork.insert(
                path_to_file_uri(&path),
                format!("data:image/png;base64,{}", encode_base64(&fs::read(path)?)),
            );
        }
        assert_eq!(artwork.len(), 6);
        let tracks = &files.local_pages.tracks;
        let mut seen = BTreeSet::new();
        for (file, data) in tracks.iter().zip(&embedded.local_pages.tracks) {
            let uri = file.cover_url.as_ref().unwrap();
            assert_eq!(artwork.get(uri), data.cover_url.as_ref());
            seen.insert(uri);
        }
        assert_eq!(seen.len(), artwork.len());
        let active = &tracks[SEED_ACTIVE_TRACK_INDEX].cover_url;
        assert_eq!(&files.playing_music.cover_url, active);
        assert_eq!(&files.shell_playback.cover_url, active);
        Ok(())
    }

    #[test]
    fn canonical_windows_and_unc_artwork_keep_reserved_filename_characters() {
        assert_eq!(
            path_to_file_uri(Path::new(r"\\?\D:\Music\夜 #1% cover.png")),
            "file:///D:/Music/%E5%A4%9C%20%231%25%20cover.png"
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\?\UNC\nas\Music\cover #1.png")),
            "file://nas/Music/cover%20%231.png"
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\nas\Music\cover.png")),
            "file://nas/Music/cover.png"
        );
        assert_eq!(
            path_to_file_uri(Path::new("/music/cover #1.png")),
            "file:///music/cover%20%231.png"
        );
    }
}

fn write_procedural_cover_png(
    path: &Path,
    tl: [u8; 3],
    br: [u8; 3],
    accent: [u8; 3],
) -> anyhow::Result<()> {
    let size = 256u32;
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(size, size);
    let mix = |a: f32, b: f32, t: f32| -> f32 { a * (1.0 - t) + b * t };

    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let fx = x as f32 / (size - 1) as f32;
        let fy = y as f32 / (size - 1) as f32;
        let diag = (fx * 0.52 + fy * 0.48).clamp(0.0, 1.0);
        let dx = fx - 0.5;
        let dy = fy - 0.5;
        let dist = (dx * dx + dy * dy).sqrt();

        // Rich diagonal sleeve gradient
        let mut r = mix(f32::from(tl[0]), f32::from(br[0]), diag);
        let mut g = mix(f32::from(tl[1]), f32::from(br[1]), diag);
        let mut b = mix(f32::from(tl[2]), f32::from(br[2]), diag);

        // Soft ambient glow in upper-left quadrant
        let glow_d = ((fx - 0.28).powi(2) + (fy - 0.26).powi(2)).sqrt();
        let glow = (1.0 - (glow_d / 0.58).clamp(0.0, 1.0)).powf(2.1) * 0.34;
        r = mix(r, f32::from(accent[0]), glow);
        g = mix(g, f32::from(accent[1]), glow);
        b = mix(b, f32::from(accent[2]), glow);

        // Concentric translucent vinyl disc emblem in center
        if dist < 0.36 {
            let disc_shade = 0.26 + 0.08 * ((dist * 95.0).sin() * 0.5 + 0.5);
            let ring_outer = (1.0 - ((dist - 0.35).abs() / 0.012).clamp(0.0, 1.0)) * 0.35;
            let ring_mid = (1.0 - ((dist - 0.23).abs() / 0.010).clamp(0.0, 1.0)) * 0.22;
            r = r * (1.0 - disc_shade) + f32::from(accent[0]) * (ring_outer + ring_mid);
            g = g * (1.0 - disc_shade) + f32::from(accent[1]) * (ring_outer + ring_mid);
            b = b * (1.0 - disc_shade) + f32::from(accent[2]) * (ring_outer + ring_mid);
        }

        // Center bright album label disc + spindle hole
        if dist < 0.13 {
            let t = 0.72;
            r = mix(r, f32::from(accent[0]), t);
            g = mix(g, f32::from(accent[1]), t);
            b = mix(b, f32::from(accent[2]), t);
        }
        if dist < 0.035 {
            r *= 0.22;
            g *= 0.22;
            b *= 0.22;
        }

        *pixel = Rgba([
            r.clamp(0.0, 255.0) as u8,
            g.clamp(0.0, 255.0) as u8,
            b.clamp(0.0, 255.0) as u8,
            255,
        ]);
    }
    img.save(path)
        .with_context(|| format!("failed to write procedural cover {}", path.display()))
}

/// Complete deterministic bundle populating every page, modal, and companion window.
#[derive(Clone, Default)]
pub struct SeededStateBundle {
    pub local_pages: LocalPagesViewModel,
    pub playing_music: PlayingMusicViewModel,
    pub dialogs: DialogsViewModel,
    pub streaming: StreamingPageModel,
    pub login: LoginPageModel,
    pub radio_podcast: RadioPodcastPageModel,
    pub network_sources: NetworkSourcesPageModel,
    pub zones: ZonesPageModel,
    pub plugins: PluginPageModel,
    pub rhine_archive: RhineLabArchiveModel,
    pub dsp_workspace: DspWorkspaceModel,
    pub appearance_workspace: AppearanceWorkspaceModel,
    pub settings_workspace: SettingsPageModel,
    pub shell_playback: ShellPlaybackState,
    pub shell_queue: QueueDrawerState,
    pub shell_hifi: HifiPanelState,
    pub mini_player_snapshot: MiniPlayerStateSnapshot,
    pub desktop_lyrics_session: DesktopLyricsSession,
    pub desktop_lyrics_clock: DesktopLyricsClockSnapshot,
    pub dynamic_island_lyrics: DynamicIslandLyricsPayload,
}

/// Startup state without demonstration tracks, queues, plugins, devices or statistics.
pub fn build_production_state_bundle() -> SeededStateBundle {
    let mut bundle = SeededStateBundle::default();
    bundle.streaming.search_status.native = true;
    bundle.streaming.search_source_filter = "all".into();
    bundle.streaming.search_status.sources = vec![
        ("all".into(), "全部音源".into()),
        ("local".into(), "本地音乐".into()),
    ];
    bundle.shell_playback.track_id = None;
    bundle.shell_playback.title.clear();
    bundle.shell_playback.artist.clear();
    bundle.shell_playback.album.clear();
    bundle.shell_playback.cover_url = None;
    bundle.shell_playback.is_playing = false;
    bundle.shell_playback.duration_sec = 0.0;
    bundle.shell_playback.position_sec = 0.0;
    bundle.shell_playback.spectrum.clear();
    bundle.shell_playback.waveform.clear();
    bundle.shell_hifi.codec.clear();
    bundle.shell_hifi.sample_rate_hz = 0;
    bundle.shell_hifi.bit_depth = 0;
    bundle.shell_hifi.bitrate_kbps = 0;
    bundle.shell_hifi.output_chain_summary.clear();
    bundle.shell_hifi.output_latency_text.clear();
    bundle.shell_hifi.gapless_active = false;
    bundle.shell_hifi.output_backend.clear();
    bundle.shell_hifi.output_device.clear();
    bundle.playing_music.track_title.clear();
    bundle.playing_music.track_artist.clear();
    bundle.playing_music.quality_badge.clear();
    bundle.dsp_workspace.scenes.clear();
    bundle.dsp_workspace.selected_scene_id.clear();
    bundle.dsp_workspace.nodes.clear();
    bundle.dsp_workspace.selected_node_id = None;
    bundle.dsp_workspace.dsp_enabled = false;
    bundle.dsp_workspace.direct_mode = true;
    bundle.dsp_workspace.eq_enabled = false;
    bundle.settings_workspace.quick_setup.folder_count = 0;
    bundle
}

/// Default sidebar entries use the same persisted navigation contract as the editor.
pub fn build_navigation_entries() -> Vec<NavigationPageEntry> {
    crate::navigation_projection::project(&Default::default())
}

/// Returns canonical `NavigationPageDefinition` list extended with Zones.
pub fn build_palette_pages() -> Vec<NavigationPageDefinition> {
    build_palette_pages_for(AppLocale::ZhCn)
}

pub fn build_palette_pages_for(locale: AppLocale) -> Vec<NavigationPageDefinition> {
    let mut pages = builtin_navigation_pages_for(locale);
    pages.push(NavigationPageDefinition {
        id: "zones".into(),
        kind: twilight_core::NavigationPageKind::Builtin,
        title: pick(locale, "音频区域与多房间同步", "Audio Zones & Multiroom Sync").into(),
        description: pick(locale, "Audio Bridge、多房间 SyncGroup、DLNA/Chromecast 投送与手机遥控",
            "Audio Bridge, multiroom sync groups, DLNA and Chromecast casting, and mobile control").into(),
        default_visible: true,
        unavailable_reason: None,
        target: twilight_core::NavigationPageTarget::Zones,
    });
    pages
}

/// Builds deterministic spectrum bins & waveform samples for visualizer preview.
pub fn compute_synthetic_visualizer(phase_sec: f64) -> AudioVisualizerSnapshot {
    let mut spectrum_bins = Vec::with_capacity(512);
    for i in 0..512 {
        let ratio = i as f32 / 512.0;
        let bass = (-((ratio - 0.08) * 14.0).powi(2)).exp() * 0.85;
        let mid = (-((ratio - 0.32) * 8.0).powi(2)).exp() * 0.62;
        let air = (-((ratio - 0.68) * 9.0).powi(2)).exp() * 0.40;
        let wave = ((i as f64 * 0.27 + phase_sec * 3.4).sin() * 0.14 + 0.86) as f32;
        spectrum_bins.push(((bass + mid + air) * wave).clamp(0.02, 0.98));
    }
    let waveform_samples: Vec<f32> = (0..256)
        .map(|i| {
            let t = i as f64 / 256.0;
            ((t * 18.0 + phase_sec * 2.0).sin() * 0.45 + (t * 43.0).cos() * 0.25) as f32
        })
        .collect();
    let oscilloscope_samples: Vec<f32> = (0..256)
        .map(|i| {
            let t = i as f64 / 256.0;
            ((t * std::f64::consts::TAU * 6.0 + phase_sec * 4.0).sin() * 0.72) as f32
        })
        .collect();

    AudioVisualizerSnapshot {
        mode: VisualizerViewMode::Spectrum,
        spectrum_bins,
        waveform_samples,
        oscilloscope_samples,
        spectrogram_history: Vec::new(),
        sample_rate_hz: 96_000,
        peak_db: -4.2,
        lufs_momentary: Some(-13.8),
        bpm: Some(118.0),
    }
}

/// Constructs rich deterministic data covering all 18 routes, 26 dialogs, DSP, Appearance,
/// Settings, and companion windows aligned with the 32 canonical reference scenes.
pub fn build_seeded_state_bundle(covers: &TourCoverAssets) -> SeededStateBundle {
    let tracks = vec![
        LibraryTrackItem {
            id: "tr-clair".into(),
            title: "Clair de Lune".into(),
            artist: "Claude Debussy".into(),
            album: "Suite bergamasque (DSD Remaster)".into(),
            duration_sec: 306.0,
            cover_url: Some(covers.cyan_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "DSD64 · 2.8MHz".into(),
            version_label: Some("DSD Remaster".into()),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-crystal".into(),
            title: "Crystal Resonance".into(),
            artist: "Rhine Lab Ensemble".into(),
            album: "Crystal Acoustics Vol. II".into(),
            duration_sec: 242.0,
            cover_url: Some(covers.purple_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 96k/24b".into(),
            version_label: Some("Hi-Res Master".into()),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-midnight".into(),
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up, We're Dreaming".into(),
            duration_sec: 244.0,
            cover_url: Some(covers.crimson_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 48k/24b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-numb".into(),
            title: "Numb".into(),
            artist: "Linkin Park".into(),
            album: "Meteora (20th Anniversary)".into(),
            duration_sec: 187.0,
            cover_url: Some(covers.amber_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 96k/24b".into(),
            version_label: Some("20th Anniversary".into()),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-river".into(),
            title: "River Flows in You".into(),
            artist: "Yiruma".into(),
            album: "First Love (20th Anniversary)".into(),
            duration_sec: 188.0,
            cover_url: Some(covers.emerald_uri.clone()),
            explicit: false,
            rating: 4,
            rating_steps: Some(8),
            format_badge: "FLAC · 44.1k/16b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-nocturne".into(),
            title: "夜曲 (Twilight Nocturne)".into(),
            artist: "周杰伦".into(),
            album: "十一月的萧邦 · Hi-Res".into(),
            duration_sec: 180.0,
            cover_url: Some(covers.blue_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 96k/24b".into(),
            version_label: Some("Hi-Res Master".into()),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-unravel".into(),
            title: "unravel (Acoustic)".into(),
            artist: "TK from 凛として時雨".into(),
            album: "Fantastic Magic".into(),
            duration_sec: 238.0,
            cover_url: Some(covers.purple_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 96k/24b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-lightyear".into(),
            title: "光年之外".into(),
            artist: "G.E.M. 邓紫棋".into(),
            album: "光年之外 · OST".into(),
            duration_sec: 235.0,
            cover_url: Some(covers.crimson_uri.clone()),
            explicit: false,
            rating: 4,
            rating_steps: Some(8),
            format_badge: "FLAC · 48k/24b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-lonely".into(),
            title: "孤勇者".into(),
            artist: "陈奕迅".into(),
            album: "孤勇者 · Single".into(),
            duration_sec: 256.0,
            cover_url: Some(covers.amber_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 48k/24b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-ocean".into(),
            title: "海阔天空".into(),
            artist: "Beyond".into(),
            album: "乐与怒 (1993 Remaster)".into(),
            duration_sec: 326.0,
            cover_url: Some(covers.cyan_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 96k/24b".into(),
            version_label: Some("1993 Remaster".into()),
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-ricefield".into(),
            title: "稻香".into(),
            artist: "周杰伦".into(),
            album: "魔杰座".into(),
            duration_sec: 223.0,
            cover_url: Some(covers.emerald_uri.clone()),
            explicit: false,
            rating: 5,
            rating_steps: Some(10),
            format_badge: "FLAC · 44.1k/16b".into(),
            version_label: None,
            ..Default::default()
        },
        LibraryTrackItem {
            id: "tr-startea".into(),
            title: "星茶会".into(),
            artist: "灰澈".into(),
            album: "星茶会 · Single".into(),
            duration_sec: 196.0,
            cover_url: Some(covers.blue_uri.clone()),
            explicit: false,
            rating: 4,
            rating_steps: Some(8),
            format_badge: "FLAC · 48k/24b".into(),
            version_label: None,
            ..Default::default()
        },
    ];

    let albums = vec![
        AlbumSummaryItem { compilation: false,
            id: "alb-lonely".into(),
            title: "孤勇者 · Single".into(),
            artist: "陈奕迅".into(),
            release_date: Some("2021-11-08".into()),
            track_count: 1,
            cover_url: Some(covers.amber_uri.clone()),
            genre: Some("Mandopop".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-lightyear".into(),
            title: "光年之外 · OST".into(),
            artist: "G.E.M. 邓紫棋".into(),
            release_date: Some("2016-12-30".into()),
            track_count: 1,
            cover_url: Some(covers.crimson_uri.clone()),
            genre: Some("Soundtrack".into()),
            rating: 4,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-rock".into(),
            title: "乐与怒 (1993 Remaster)".into(),
            artist: "Beyond".into(),
            release_date: Some("1993-05-14".into()),
            track_count: 1,
            cover_url: Some(covers.cyan_uri.clone()),
            genre: Some("Cantopop Rock".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-capricorn".into(),
            title: "魔杰座".into(),
            artist: "周杰伦".into(),
            release_date: Some("2008-10-15".into()),
            track_count: 1,
            cover_url: Some(covers.emerald_uri.clone()),
            genre: Some("Mandopop".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-chopin".into(),
            title: "十一月的萧邦 · Hi-Res".into(),
            artist: "周杰伦".into(),
            release_date: Some("2005-11-01".into()),
            track_count: 1,
            cover_url: Some(covers.blue_uri.clone()),
            genre: Some("Mandopop".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-startea".into(),
            title: "星茶会 · Single".into(),
            artist: "灰澈".into(),
            release_date: Some("2020-04-12".into()),
            track_count: 1,
            cover_url: Some(covers.purple_uri.clone()),
            genre: Some("Electronic".into()),
            rating: 4,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-crystal".into(),
            title: "Crystal Acoustics Vol. II".into(),
            artist: "Rhine Lab Ensemble".into(),
            release_date: Some("2025-08-20".into()),
            track_count: 1,
            cover_url: Some(covers.purple_uri.clone()),
            genre: Some("Ambient Electronic".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-fantastic".into(),
            title: "Fantastic Magic".into(),
            artist: "TK from 凛として時雨".into(),
            release_date: Some("2014-08-27".into()),
            track_count: 1,
            cover_url: Some(covers.crimson_uri.clone()),
            genre: Some("J-Rock".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-firstlove".into(),
            title: "First Love (20th Anniversary)".into(),
            artist: "Yiruma".into(),
            release_date: Some("2021-12-01".into()),
            track_count: 1,
            cover_url: Some(covers.emerald_uri.clone()),
            genre: Some("Minimal Piano".into()),
            rating: 4,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-hurryup".into(),
            title: "Hurry Up, We're Dreaming".into(),
            artist: "M83".into(),
            release_date: Some("2011-10-18".into()),
            track_count: 1,
            cover_url: Some(covers.blue_uri.clone()),
            genre: Some("Synthpop".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-meteora".into(),
            title: "Meteora (20th Anniversary)".into(),
            artist: "Linkin Park".into(),
            release_date: Some("2023-04-07".into()),
            track_count: 1,
            cover_url: Some(covers.amber_uri.clone()),
            genre: Some("Alternative Rock".into()),
            rating: 5,
        },
        AlbumSummaryItem { compilation: false,
            id: "alb-debussy".into(),
            title: "Suite bergamasque (DSD Remaster)".into(),
            artist: "Claude Debussy".into(),
            release_date: Some("2024-03-14".into()),
            track_count: 1,
            cover_url: Some(covers.cyan_uri.clone()),
            genre: Some("Classical Piano".into()),
            rating: 5,
        },
    ];

    let artists = vec![
        ArtistProfileModel {
            id: "art-eason".into(),
            name: "陈奕迅".into(),
            aliases: vec!["Eason Chan".into()],
            bio: "华语流行乐坛极具感染力的男歌手与音乐表演者。".into(),
            cover_url: Some(covers.amber_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-huiche".into(),
            name: "灰澈".into(),
            aliases: vec![],
            bio: "独立轻音乐与星际电子旋律创作者。".into(),
            cover_url: Some(covers.purple_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-jay".into(),
            name: "周杰伦".into(),
            aliases: vec!["Jay Chou".into()],
            bio: "融合古典钢琴、R&B 与中国风的华语创作歌手。".into(),
            cover_url: Some(covers.blue_uri.clone()),
            album_count: 2,
            track_count: 2,
        },
        ArtistProfileModel {
            id: "art-beyond".into(),
            name: "Beyond".into(),
            aliases: vec![],
            bio: "香港殿堂级摇滚乐队，以人文关怀与热忱旋律闻名。".into(),
            cover_url: Some(covers.cyan_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-debussy".into(),
            name: "Claude Debussy".into(),
            aliases: vec!["德彪西".into()],
            bio: "法国印象派作曲大师，代表作《贝加莫组曲·月光》。".into(),
            cover_url: Some(covers.cyan_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-gem".into(),
            name: "G.E.M. 邓紫棋".into(),
            aliases: vec!["Gloria Tang".into()],
            bio: "实力派唱作女歌手与音乐制作人。".into(),
            cover_url: Some(covers.crimson_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-lp".into(),
            name: "Linkin Park".into(),
            aliases: vec!["林肯公园".into()],
            bio: "美国另类摇滚与电子核代表乐队。".into(),
            cover_url: Some(covers.amber_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-m83".into(),
            name: "M83".into(),
            aliases: vec![],
            bio: "法国梦幻合成器电子乐团，极具电影宽银幕质感。".into(),
            cover_url: Some(covers.crimson_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-rhine".into(),
            name: "Rhine Lab".into(),
            aliases: vec!["莱茵声学实验室".into()],
            bio: "专注高解析空间声场与模拟磁带重制档案计划。".into(),
            cover_url: Some(covers.emerald_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-rhine-ens".into(),
            name: "Rhine Lab Ensemble".into(),
            aliases: vec![],
            bio: "室内弦乐与合成器声学实验合奏团。".into(),
            cover_url: Some(covers.purple_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-tk".into(),
            name: "TK from 凛として時雨".into(),
            aliases: vec!["北嶋徹".into()],
            bio: "日本前卫摇滚主唱、吉他手与编曲家。".into(),
            cover_url: Some(covers.blue_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
        ArtistProfileModel {
            id: "art-yiruma".into(),
            name: "Yiruma".into(),
            aliases: vec!["李闰珉".into()],
            bio: "韩国新世纪钢琴作曲家与演奏家。".into(),
            cover_url: Some(covers.emerald_uri.clone()),
            album_count: 1,
            track_count: 1,
        },
    ];

    let genres = vec![
        GenreSummaryItem {
            name: "Mandopop".into(),
            track_count: 4,
            album_count: 4,
            added_at: 0,
            cover_url: None,
        },
        GenreSummaryItem {
            name: "Ambient Electronic".into(),
            track_count: 3,
            album_count: 3,
            added_at: 0,
            cover_url: None,
        },
        GenreSummaryItem {
            name: "Classical & Piano".into(),
            track_count: 2,
            album_count: 2,
            added_at: 0,
            cover_url: None,
        },
        GenreSummaryItem {
            name: "Rock & Alternative".into(),
            track_count: 3,
            album_count: 3,
            added_at: 0,
            cover_url: None,
        },
    ];

    let playlists = vec![PlaylistCardItem {
        pinned: false,
        external_source_label: None,
        id: "pl-favorites".into(),
        title: "我收藏的音乐".into(),
        track_count: 0,
        is_aggregate: false,
        rule_summary: None,
        cover_url: None,
    }];

    // Analytics defaults to empty grooved-vinyl state matching `21_analytics.png` until real plays accumulate.
    let analytics = ListeningAnalyticsModel {
        total_plays: 0,
        total_minutes: 0,
        distinct_tracks: 0,
        streak_days: 0,
        range_label: "全部时间".into(),
        top_artists: Vec::new(),
        top_tracks: Vec::new(),
        daily_activity_minutes: Vec::new(),
    };

    let active_track = &tracks[SEED_ACTIVE_TRACK_INDEX];

    let local_pages = LocalPagesViewModel {
        theme_mode: ThemeMode::Dark,
        preset_id: BuiltInThemePresetId::TwilightEchoDefault,
        home_page_mode: HomePageMode::Local,
        route: LocalPageRoute::Home,
        viewport_width_px: 1495.0,
        catalog_removed_count: 0,
        catalog_notice: String::new(),
        total_library_tracks: tracks.len(),
        total_library_duration_sec: tracks.iter().map(|track| track.duration_sec).sum(),
        content_revision: 1,
        history_revision: 1,
        search_query: String::new(),
        song_display_mode: SongListDisplayMode::Table,
        detail_section: LibraryDetailSection::Tracks,
        recent_scope: RecentScope::Device,
        active_genre: None,
        album_view: Default::default(),
        album_all_favorited: None,
        album_action_pending: false,
        album_action_message: None,
        album_action_error: false,
        album_rating: None,
        album_metadata: None,
        album_metadata_error: None,
        album_detail_facts: None,
        selected_album: albums.get(4).cloned(),
        selected_artist: artists.get(2).cloned(),
        artist_identity: Default::default(),
        tracks: tracks.clone(),
        albums,
        artists,
        genres,
        focus_rules: Vec::new(),
        tags: Vec::new(),
        ratings_filter: None,
        exploration_shelves: Vec::new(),
        selected_playlist: None,
        playlist_playback_pending: false,
        playlist_search_query: String::new(),
        playlist_migration_conflicts: 0,
        playlist_migration_replacements: 0,
        playlist_migration_error: None,
        playlists,
        recent_tracks: tracks.clone(),
        added_tracks: tracks.clone(),
        analytics,
        active_track_id: Some(active_track.id.clone()),
        online_search_enabled: false,
        sort_label: "名称 A-Z".into(),
        ..Default::default()
    };

    let lyric_lines = vec![
        LyricLineModel {
            row_key: "l0".into(),
            start_sec: Some(0.5),
            end_sec: Some(4.8),
            timed: true,
            text: "Beneath the lanterns by the quiet bay".into(),
            translation: Some("静谧港湾的灯火之下".into()),
            romanization: None,
            words: vec![
                LyricWordItem {
                    text: "Beneath ".into(),
                    start_sec: 0.5,
                    end_sec: 1.4,
                },
                LyricWordItem {
                    text: "the lanterns ".into(),
                    start_sec: 1.4,
                    end_sec: 2.8,
                },
                LyricWordItem {
                    text: "by the quiet bay".into(),
                    start_sec: 2.8,
                    end_sec: 4.8,
                },
            ],
            voices: vec![],
        },
        LyricLineModel {
            row_key: "l1".into(),
            start_sec: Some(5.0),
            end_sec: Some(11.2),
            timed: true,
            text: "Night breeze drifts across the quiet coastal tide".into(),
            translation: Some("夜风拂过安静的海岸线".into()),
            romanization: None,
            words: vec![
                LyricWordItem {
                    text: "Night breeze ".into(),
                    start_sec: 5.0,
                    end_sec: 6.4,
                },
                LyricWordItem {
                    text: "drifts across ".into(),
                    start_sec: 6.4,
                    end_sec: 8.1,
                },
                LyricWordItem {
                    text: "the quiet ".into(),
                    start_sec: 8.1,
                    end_sec: 9.6,
                },
                LyricWordItem {
                    text: "coastal tide".into(),
                    start_sec: 9.6,
                    end_sec: 11.2,
                },
            ],
            voices: vec![LyricVoiceLayerModel {
                translation_words: vec![],
                romanization_words: vec![],
                voice_key: "lead-start".into(),
                role: twilight_gpu_fx::lyric_fx::LyricVoiceRole::Lead,
                lane: LyricVoiceLane::Start,
                start_sec: Some(5.0),
                end_sec: Some(11.2),
                text: "Night breeze drifts across the quiet coastal tide".into(),
                words: vec![],
                translation: Some("夜风拂过安静的海岸线".into()),
                romanization: None,
            }],
        },
        LyricLineModel {
            row_key: "l2".into(),
            start_sec: Some(11.6),
            end_sec: Some(17.8),
            timed: true,
            text: "Every note traces echoes through the silver sky".into(),
            translation: Some("每颗音符在银色夜空留下回响".into()),
            romanization: None,
            words: vec![
                LyricWordItem {
                    text: "Every note ".into(),
                    start_sec: 11.6,
                    end_sec: 13.4,
                },
                LyricWordItem {
                    text: "traces echoes ".into(),
                    start_sec: 13.4,
                    end_sec: 15.6,
                },
                LyricWordItem {
                    text: "through the silver sky".into(),
                    start_sec: 15.6,
                    end_sec: 17.8,
                },
            ],
            voices: vec![],
        },
        LyricLineModel {
            row_key: "l3".into(),
            start_sec: Some(18.2),
            end_sec: Some(24.5),
            timed: true,
            text: "In the twilight resonance we stay awhile".into(),
            translation: Some("在暮色回响里片刻停留".into()),
            romanization: None,
            words: vec![],
            voices: vec![],
        },
        LyricLineModel {
            row_key: "l4".into(),
            start_sec: Some(25.0),
            end_sec: Some(31.5),
            timed: true,
            text: "Soft piano notes dissolve into the midnight rain".into(),
            translation: Some("轻柔琴音融化进午夜细雨".into()),
            romanization: None,
            words: vec![],
            voices: vec![],
        },
    ];

    let playing_music = PlayingMusicViewModel {
        theme_mode: ThemeMode::Dark,
        track_title: active_track.title.clone(),
        track_artist: active_track.artist.clone(),
        track_album: active_track.album.clone(),
        cover_url: active_track.cover_url.clone(),
        quality_badge: "FLAC 24-bit · 96 kHz".into(),
        source_badge: Some("WASAPI".into()),
        lyric_offset_seconds: 0.,
        position_sec: 7.0,
        duration_sec: active_track.duration_sec,
        is_playing: false,
        order_mode: PlaybackOrderMode::ListLoop,
        is_favorite: false,
        viewport_width_px: 1495.0,
        viewport_height_px: 883.0,
        visualizer_open: false,
        customizer_open: false,
        visualizer: compute_synthetic_visualizer(7.0),
        appearance: LyricsAppearanceSettings::default(),
        show_translation: true,
        show_romanization: false,
        movie: Default::default(),
        mv_enabled: false,
        mv_mode: MvDisplayMode::Ambient,
        mv_chrome_revealed: true,
        mv_original_audio: false,
        lines: lyric_lines,
    };

    let dialogs = DialogsViewModel {
        release_browser: Default::default(),
        versions: Default::default(),
        album_rating: None,
        album_rating_title: String::new(),
        command_palette: Default::default(),
        queue_workspace: Default::default(),
        playlist_save_pending: false,
        playlist_dialog_mode: twilight_pages::dialogs::PlaylistDialogMode::Create,
        playlist_dialog_error: String::new(),
        active_dialog: None,
        onboarding_step: 0,
        onboarding: None,
        command_query: String::new(),
        track_editor: TrackTagEditorModel {
            track_id: active_track.id.clone(),
            title: active_track.title.clone(),
            artist: active_track.artist.clone(),
            album: active_track.album.clone(),
            album_artist: active_track.artist.clone(),
            year: "2005".into(),
            track_number: "1".into(),
            genre: "Mandopop".into(),
            comment: "Hi-Res 96kHz/24bit Studio Master".into(),
            codec_summary: "FLAC 24-bit / 96.0 kHz".into(),
            sample_rate_hz: 96_000,
            bit_depth: 24,
        },
        album_edit_title: active_track.album.clone(),
        import_folders: vec![
            "D:\\Music\\Lossless Masters".into(),
            "E:\\Soundtracks\\Ambient Archive".into(),
        ],
        external_playlist_input: String::new(),
        playlist_name_input: "深夜 Hi-Res 试音室".into(),
        selected_zone_name: "此电脑主会话".into(),
        stats_clear_scope: "All Time".into(),
        navigation_editor: Default::default(),
        playlist_migration: Default::default(),
        navigation_page_toggles: build_navigation_entries()
            .into_iter()
            .map(|p| (p.id, p.title, p.visible))
            .collect(),
        task_archive: Default::default(),
        metadata_consent: Default::default(),
        task_center_open: false,
        do_not_disturb: false,
        tasks: vec![NoticeTaskItem {
            id: "task-sync".into(),
            title: "本地音乐库增量同步完成".into(),
            detail: "已扫描 12 首曲目、12 张专辑与 12 位艺术家".into(),
            progress_percent: Some(100),
            unread: true,
        }],
        experience_flyout_open: false,
        experience_flyout_title: "Audio Engine Telemetry".into(),
        experience_flyout_body: "32-bit float audio pipeline running at 96 kHz with zero dropouts."
            .into(),
        ..Default::default()
    };

    let streaming_tracks = vec![
        StreamingTrackItem {
            id: "st-1".into(),
            title: "夜曲 (Twilight Nocturne)".into(),
            artist: "周杰伦".into(),
            artist_id: Some("sa-1".into()),
            album: "十一月的萧邦 · Hi-Res".into(),
            album_id: Some("salb-1".into()),
            duration_sec: 180.0,
            cover_url: Some(covers.blue_uri.clone()),
            explicit: false,
            liked: true,
            downloadable: true,
            mv_id: Some("mv-1".into()),
            source_label: Some("Hi-Res".into()),
            cloud_song_id: None,
            bitrate_kbps: Some(2116),
            file_size_bytes: Some(46_120_000),
        },
        StreamingTrackItem {
            id: "st-2".into(),
            title: "Crystal Resonance".into(),
            artist: "Rhine Lab Ensemble".into(),
            artist_id: Some("sa-2".into()),
            album: "Crystal Acoustics Vol. II".into(),
            album_id: Some("salb-2".into()),
            duration_sec: 242.0,
            cover_url: Some(covers.purple_uri.clone()),
            explicit: false,
            liked: false,
            downloadable: true,
            mv_id: None,
            source_label: Some("SQ 无损".into()),
            cloud_song_id: Some("cloud-2".into()),
            bitrate_kbps: Some(1411),
            file_size_bytes: Some(28_400_000),
        },
    ];

    let streaming = StreamingPageModel {
        search_status: Default::default(),
        active_provider_id: "ncm-provider".into(),
        providers: vec![StreamingProviderOption {
            id: "ncm-provider".into(),
            name: "网易云音乐".into(),
            accent_color: Some("#ef4444".into()),
            available: true,
            logged_in: false,
            supports_home: true,
            supports_discovery: true,
            supports_library: true,
            supports_cloud: true,
            supports_albums: true,
            supports_artists: true,
            user_display: None,
        }],
        active_tab: StreamingTab::Home,
        search_query: String::new(),
        search_kind: StreamingSearchKind::Songs,
        search_source_filter: "all".into(),
        search_source_options: vec!["all".into(), "ncm-provider".into()],
        search_loading: false,
        search_error: None,
        search_total: 2,
        search_has_more: false,
        search_tracks: streaming_tracks.clone(),
        search_albums: vec![StreamingAlbumCard {
            id: "salb-1".into(),
            title: "十一月的萧邦 · Hi-Res".into(),
            artist: "周杰伦".into(),
            artist_id: Some("sa-1".into()),
            cover_url: Some(covers.blue_uri.clone()),
            year: Some("2005".into()),
            release_type: Some("Album".into()),
            track_count: 12,
        }],
        search_playlists: vec![StreamingPlaylistCard {
            id: "spl-1".into(),
            title: "Hi-Res 电子与新古典精选".into(),
            creator: "Twilight Curator".into(),
            cover_url: Some(covers.cyan_uri.clone()),
            track_count: 45,
            play_count_text: Some("18.4万".into()),
            description: Some("高质量无损人声与环境氛围选集".into()),
        }],
        search_artists: vec![StreamingArtistCard {
            id: "sa-1".into(),
            name: "周杰伦".into(),
            avatar_url: Some(covers.blue_uri.clone()),
            alias: Some("Jay Chou".into()),
            track_count: 120,
            album_count: 15,
            followed: true,
        }],
        daily_tracks: streaming_tracks.clone(),
        personal_fm_track: streaming_tracks.first().cloned(),
        personal_fm_active: false,
        rec_sections: vec![StreamingRecSection {
            key: "radar".into(),
            title: "私人雷达 · High-Resolution Radar".into(),
            subtitle: Some("根据你常听的 96 kHz 无损曲目生成".into()),
            tracks: streaming_tracks.clone(),
        }],
        recommend_playlists: vec![
            StreamingPlaylistCard {
                id: "rp-1".into(),
                title: "夜晚听雨写代码 · 48kHz+".into(),
                creator: "Twilight Echo".into(),
                cover_url: Some(covers.emerald_uri.clone()),
                track_count: 32,
                play_count_text: Some("42万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "rp-2".into(),
                title: "氛围声景与胶片原声".into(),
                creator: "Editorial".into(),
                cover_url: Some(covers.amber_uri.clone()),
                track_count: 24,
                play_count_text: Some("29万".into()),
                description: None,
            },
        ],
        toplists: vec![
            StreamingToplistCard {
                id: "top-rising".into(),
                name: "飙升榜".into(),
                cover_url: Some(covers.blue_uri.clone()),
                update_frequency: "每天更新".into(),
                preview_tracks: vec![
                    "1. 夜曲 (Twilight Nocturne)".into(),
                    "2. Crystal Resonance".into(),
                    "3. 光年之外".into(),
                ],
                description: None,
            },
            StreamingToplistCard {
                id: "top-new".into(),
                name: "新歌榜".into(),
                cover_url: Some(covers.cyan_uri.clone()),
                update_frequency: "每天更新".into(),
                preview_tracks: vec![
                    "1. 星茶会".into(),
                    "2. Midnight City".into(),
                    "3. unravel (Acoustic)".into(),
                ],
                description: None,
            },
            StreamingToplistCard {
                id: "top-original".into(),
                name: "原创榜".into(),
                cover_url: Some(covers.crimson_uri.clone()),
                update_frequency: "每周四更新".into(),
                preview_tracks: vec![
                    "1. Clair de Lune".into(),
                    "2. River Flows in You".into(),
                    "3. 稻香".into(),
                ],
                description: None,
            },
            StreamingToplistCard {
                id: "top-hot".into(),
                name: "热歌榜".into(),
                cover_url: Some(covers.amber_uri.clone()),
                update_frequency: "每周四更新".into(),
                preview_tracks: vec!["1. 孤勇者".into(), "2. 海阔天空".into(), "3. Numb".into()],
                description: None,
            },
        ],
        toplists_expanded: false,
        discovery_categories: vec![
            StreamingDiscoveryCategory {
                id: "全部".into(),
                name: "全部风格".into(),
                group: None,
            },
            StreamingDiscoveryCategory {
                id: "华语".into(),
                name: "华语流行".into(),
                group: None,
            },
            StreamingDiscoveryCategory {
                id: "古典".into(),
                name: "古典钢琴".into(),
                group: None,
            },
        ],
        selected_category: "全部".into(),
        discovery_order: "hot".into(),
        discovery_high_quality: false,
        discovery_playlists: vec![
            StreamingPlaylistCard {
                id: "dp-1".into(),
                title: "华语经典金曲｜每一句都是青春的回响".into(),
                creator: "网易云官方".into(),
                cover_url: Some(covers.crimson_uri.clone()),
                track_count: 68,
                play_count_text: Some("2534.3万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-2".into(),
                title: "深夜爵士与钢琴｜微醺雨夜独处歌单".into(),
                creator: "Midnight Curated".into(),
                cover_url: Some(covers.blue_uri.clone()),
                track_count: 42,
                play_count_text: Some("1986.2万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-3".into(),
                title: "高解析 Hi-Res 试音人声精选集".into(),
                creator: "HiFi Lab".into(),
                cover_url: Some(covers.cyan_uri.clone()),
                track_count: 50,
                play_count_text: Some("1620.8万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-4".into(),
                title: "写代码专用｜极致沉浸氛围电子与纯音乐".into(),
                creator: "Flow State".into(),
                cover_url: Some(covers.emerald_uri.clone()),
                track_count: 74,
                play_count_text: Some("1412.5万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-5".into(),
                title: "日系摇滚与动画原声燃曲精选".into(),
                creator: "Tokyo Sound".into(),
                cover_url: Some(covers.amber_uri.clone()),
                track_count: 60,
                play_count_text: Some("1180.4万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-6".into(),
                title: "新古典室内乐｜温柔治愈的弦乐午后".into(),
                creator: "Chamber Works".into(),
                cover_url: Some(covers.purple_uri.clone()),
                track_count: 38,
                play_count_text: Some("968.1万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-7".into(),
                title: "粤语黄金年代｜港乐怀旧无损典藏".into(),
                creator: "Cantopop Club".into(),
                cover_url: Some(covers.cyan_uri.clone()),
                track_count: 85,
                play_count_text: Some("842.7万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-8".into(),
                title: "公路旅行与落日合成器 Synthwave".into(),
                creator: "Sunset FM".into(),
                cover_url: Some(covers.amber_uri.clone()),
                track_count: 46,
                play_count_text: Some("735.9万".into()),
                description: None,
            },
            StreamingPlaylistCard {
                id: "dp-9".into(),
                title: "电影原声大碟｜史诗配乐与情感瞬间".into(),
                creator: "Cinema Score".into(),
                cover_url: Some(covers.blue_uri.clone()),
                track_count: 52,
                play_count_text: Some("619.0万".into()),
                description: None,
            },
        ],
        discovery_has_more: true,
        liked_tracks: streaming_tracks.clone(),
        user_playlists: Vec::new(),
        cloud_songs: streaming_tracks,
        cloud_total: 2,
        cloud_has_more: false,
        cloud_pending_files: Vec::new(),
        cloud_transfers: vec![CloudTransferTaskItem {
            transfer_id: "tx-1".into(),
            kind: "upload".into(),
            handle: None,
            cloud_song_id: Some("cloud-2".into()),
            file_name: "Crystal Resonance.flac".into(),
            stage: "completed".into(),
            percent: Some(100.0),
            bytes_transferred: 28_400_000,
            bytes_total: Some(28_400_000),
            message: "上传完成".into(),
            error: None,
        }],
        detail: None,
        selected_track_ids: BTreeSet::new(),
        current_playing_track_id: Some("st-1".into()),
        loading: false,
        error: None,
    };

    let login = LoginPageModel {
        providers: vec![LoginProviderCardModel {
            id: "ncm-provider".into(),
            name: "网易云音乐".into(),
            description: "支持二维码扫码、手机验证码、密码与 Cookie 导入".into(),
            available: true,
            logged_in: false,
            user_nickname: None,
            user_id: None,
            avatar_url: None,
            supports_qr: true,
            supports_phone_captcha: true,
            supports_password: true,
            supports_cookie: true,
            supports_server: false,
            error: None,
        }],
        selected_provider_id: Some("ncm-provider".into()),
        active_method: LoginMethod::QrCode,
        qr_status: QrLoginStatus::Ready,
        ..LoginPageModel::default()
    };

    // Match `19_radio_podcast.png`: empty saved radio stations by default, with live directory & podcasts ready.
    let radio_podcast = RadioPodcastPageModel {
        tab: RadioPodcastTab::Radio,
        stations: Vec::new(),
        directory_results: vec![RadioBrowserResult {
            homepage: None,
            station_uuid: "rb-1".into(),
            name: "SomaFM Groove Salad · Ambient/Downtempo".into(),
            stream_url: "https://ice1.somafm.com/groovesalad-256-mp3".into(),
            country_code: Some("US".into()),
            codec: Some("MP3".into()),
            bitrate_kbps: Some(256),
            tags: vec!["ambient".into(), "downtempo".into()],
            votes: 1842,
        }],
        subscriptions: vec![PodcastSubscriptionItem {
            id: "pod-1".into(),
            title: "声学漫谈 · Mastering Notes".into(),
            author: Some("Twilight Sound Journal".into()),
            feed_url: "https://example.com/mastering.xml".into(),
            cover_url: Some(covers.cyan_uri.clone()),
            episode_count: 24,
            last_error: None,
            episodes: vec![PodcastEpisodeItem {
                guid: "ep-24".into(),
                title: "Ep.24: 从 WASAPI 独占模式到房间声学校准".into(),
                duration_sec: 2640.0,
                progress_sec: 720.0,
                playback_rate: 1.0,
                published_at: Some("2025-10-18".into()),
                completed: false,
                summary: Some("深入聊聊数字重采样、头room 保护与 DSD 传输。".into()),
                audio_url: "https://example.com/ep24.m4a".into(),
            }],
        }],
        selected_podcast_id: Some("pod-1".into()),
        active_station_id: None,
        ..RadioPodcastPageModel::default()
    };

    // Match `18_network_sources.png`: clean empty state with cache panel ready (`0 个文件 / 0 B`).
    let network_sources = NetworkSourcesPageModel {
        view_mode: NetworkViewMode::Profiles,
        profiles: Vec::new(),
        browsing_profile_id: None,
        current_path: "/".into(),
        entries: Vec::new(),
        total_entries: 0,
        cache_status: NetworkCacheStatus {
            total_bytes: 0,
            entry_count: 0,
            max_bytes: 2 * 1024 * 1024 * 1024,
        },
        ..NetworkSourcesPageModel::default()
    };

    // Match `20_zones.png`: single primary zone `此电脑主会话` playing `夜曲 (Twilight Nocturne)`.
    let zones = ZonesPageModel {
        ready: true,
        selected_zone_id: Some("zone-local".into()),
        selected_group_id: None,
        zones: vec![ZoneDeviceCard {
            id: "zone-local".into(),
            name: "此电脑主会话".into(),
            kind: ZoneKind::Local,
            selected: true,
            connected: true,
            transport_error: None,
            transport_clock: Some((7., 180.)),
            playing: false,
            group_id: None,
            track_title: Some(active_track.title.clone()),
            track_artist: Some(active_track.artist.clone()),
            cover_url: active_track.cover_url.clone(),
            volume: 0.72,
            volume_trim_db: 0.0,
            peer_name: None,
            telemetry: Some(ZoneOutputTelemetry {
                clock_offset_ms: Some(0.0),
                rtt_ms: Some(0.1),
                drift_ppm: Some(0.0),
                pi_rate_correction_ppm: 0.0,
                buffer_fill_ms: 18.0,
                dsp_delay_ms: 0.0,
                wire_format: "float32-le".into(),
                sample_rate_hz: 96_000,
                channels: 2,
            }),
        }],
        sync_groups: Vec::new(),
        bridge_host: ZoneBridgeHostSettings {
            supported: true,
            hosting: false,
            receiving: false,
            wire_format: "float32-le".into(),
            sample_rate_hz: 96_000,
            channels: 2,
            invitation_uri: None,
            invitation_revealed: false,
        },
        remote: RemoteControlStatusModel {
            enabled: false,
            running: false,
            server_name: "Twilight Echo Desktop".into(),
            port: Some(18666),
            pin: None,
            discovery_status: "未启动".into(),
            paired: false,
            client_count: 0,
            urls: Vec::new(),
            qr_data_uri: None,
            pairing_requests: Vec::new(),
            trusted_devices: Vec::new(),
            last_error: None,
        },
        ..ZonesPageModel::default()
    };

    let plugins = PluginPageModel {
        active_tab: PluginTab::Installed,
        search_query: String::new(),
        category_filter: PluginCategoryFilter::All,
        author_filter: String::new(),
        dev_mode: false,
        installed: vec![InstalledPluginItem {
            id: "ncm-provider".into(),
            name: "网易云音乐源".into(),
            version: "1.1.4".into(),
            author: "Px-asen".into(),
            description: "网易云音乐官方音源扩展，支持每日推荐、发现歌单、个人云盘与无损音质播放。"
                .into(),
            types: vec!["provider".into()],
            built_in: true,
            enabled: true,
            status: "active".into(),
            has_settings: true,
            has_experiences: false,
            error: None,
        }],
        market: vec![MarketPluginItem {
            id: "opra-auto-eq".into(),
            name: "OPRA 耳机频响智能适配".into(),
            version: "1.5.0".into(),
            author: "Twilight DSP Community".into(),
            description: "自动匹配已连接耳机的 Harman / Diffuse Field OPRA 参量均衡曲线。".into(),
            types: vec!["dsp".into(), "tool".into()],
            tags: vec!["eq".into(), "headphones".into()],
            repository: Some("https://github.com/TwilightEcho/plugins".into()),
            install_state: "available".into(),
            signature_status: "verified".into(),
            key_fingerprint_sha256: Some("9f4a:c20e:81bd".into()),
            trust_tone: PluginTrustTone::Verified,
            permissions: vec!["dsp:read".into(), "dsp:write".into()],
        }],
        index_status: Some(PluginIndexStatusBanner {
            source_label: "Twilight Official Registry".into(),
            source_url: "https://plugins.twilight-echo.dev/index.json".into(),
            last_fetched_at: Some("2026-11-19 00:00".into()),
            expires_at: None,
            stale: false,
            expired: false,
            origin_verified: true,
            error: None,
        }),
        busy_ids: BTreeSet::new(),
        loading: false,
        error: None,
        warning: None,
    };

    let rhine_archive = RhineLabArchiveModel {
        album_title: active_track.album.clone(),
        artist: active_track.artist.clone(),
        year: Some(2005),
        label_company: Some("JVR Music".into()),
        catalog_number: Some("TE-LP-006".into()),
        cover_url: active_track.cover_url.clone(),
        media_kind: RhineMediaKind::VinylLp,
        tone: RhineTone::Night,
        playing: false,
        progress_ratio: 0.04,
        spin_angle_rad: 0.8,
        yaw_deg: -14.0,
        tilt_deg: 28.0,
        tracks: vec![RhineArchiveTrack {
            id: active_track.id.clone(),
            track_number: 1,
            title: active_track.title.clone(),
            artist: active_track.artist.clone(),
            duration_sec: active_track.duration_sec,
            format_badge: active_track.format_badge.clone(),
            edition_tags: vec!["Hi-Res Master".into()],
        }],
        active_track_id: Some(active_track.id.clone()),
        mb_status: RhineMatchStatus::Matched,
        credits: vec![RhineCreditPerson {
            name: "周杰伦".into(),
            role: "Composer · Piano · Vocal".into(),
            source: "MusicBrainz".into(),
            track_title: Some(active_track.title.clone()),
            url: None,
        }],
        qq_status: RhineMatchStatus::Matched,
        ..RhineLabArchiveModel::default()
    };

    // Match `10_dsp_rack.png` & `11_equalizer.png`: Direct mode default, flat 10-band Graphic EQ,
    // `Default` scene, full processor chain with `ReplayGain` selected.
    let dsp_workspace = DspWorkspaceModel {
        active_tab: AudioWorkspaceTab::DspRack,
        dsp_enabled: false,
        direct_mode: true,
        clip_guard: true,
        scenes: vec![DspSceneSummary {
            id: "scene-default".into(),
            name: "Default".into(),
            enabled: true,
            pinned: false,
            priority: 0,
            rules: DspSceneRuleSummary::default(),
        }],
        selected_scene_id: "scene-default".into(),
        nodes: vec![
            DspNodeView::new("node-rg", DspNodeKind::ReplayGain),
            DspNodeView::new("node-eq", DspNodeKind::Equalizer),
            DspNodeView::new("node-conv", DspNodeKind::Convolver),
            DspNodeView::new("node-xfeed", DspNodeKind::Crossfeed),
            DspNodeView::new("node-matrix", DspNodeKind::ChannelMatrix),
            DspNodeView::new("node-strip", DspNodeKind::ChannelStrip),
            DspNodeView::new("node-bass", DspNodeKind::BassManagement),
            DspNodeView::new("node-gate", DspNodeKind::Gate),
            DspNodeView::new("node-comp", DspNodeKind::Compressor),
            DspNodeView::new("node-mbcomp", DspNodeKind::MultibandCompressor),
            DspNodeView::new("node-stereo", DspNodeKind::StereoField),
            DspNodeView::new("node-loudness", DspNodeKind::LoudnessContour),
            DspNodeView::new("node-lim", DspNodeKind::TruePeakLimiter),
            DspNodeView::new("node-meter", DspNodeKind::Meter),
        ],
        selected_node_id: Some("node-rg".into()),
        output_stage: DspOutputStageModel {
            actual_sample_rate_hz: Some(96_000),
            source_sample_rate_hz: Some(96_000),
            ..DspOutputStageModel::default()
        },
        eq_enabled: false,
        eq_mode: EqMode::Graphic,
        eq_preamp_db: 0.0,
        eq_bands: default_eq_bands_10(),
        selected_band_idx: 0,
        active_eq_preset_id: "flat".into(),
        eq_sample_rate_hz: 96_000.0,
        opra_profiles: Vec::new(),
        vst3_enabled: true,
        vst3_catalog: Vec::new(),
        ack_revision: None,
        status_message: "所有改动已保存 · Direct 直通模式".into(),
        ..DspWorkspaceModel::default()
    };

    let mut appearance_workspace = AppearanceWorkspaceModel {
        active_tab: AppearanceWorkspaceTab::Adjust,
        tone: ThemeTone::Dark,
        active_part: AppearancePartId::Overview,
        studio_domain: ThemeStudioDomain::Presets,
        preview_surface: ThemePreviewSurface::Dashboard,
        selected_preset_id: BuiltInThemePresetId::TwilightEchoDefault.as_str().into(),
        cover_accent_enabled: true,
        contrast_guard_mode: ContrastGuardMode::Warn,
        active_layer_scope: AppearanceLayerScope::PlayerBar,
        ..AppearanceWorkspaceModel::default()
    };
    if let Some(tones) = appearance_workspace
        .layers
        .scopes
        .get_mut(&AppearanceLayerScope::PlayerBar)
    {
        tones.dark.material.mode = ComponentMaterialMode::LiquidGlass;
    }

    let settings_workspace = SettingsPageModel {
        active_section: SettingsSectionKey::Overview,
        quick_setup: SettingsQuickSetupModel {
            open: true,
            folder_count: 2,
            device_name: "默认音频输出 (WASAPI)".into(),
            theme_name: "Twilight Default".into(),
        },
        bridge: BridgeOutputModel {
            manage: true,
            supported: true,
            hosting: false,
            receiving: false,
            selected_output_id: "local".into(),
            bridge_available: true,
            bridge_connected: false,
            bridge_name: "此电脑主会话".into(),
            group_id: None,
            invitation: String::new(),
            peer_input: String::new(),
            host_sample_rate_hz: 96_000,
            signal_chain_summary: "96.0 kHz -> 32-bit Float -> WASAPI".into(),
            error: String::new(),
            notice: "Bridge 已就绪".into(),
            busy: false,
            sample_rate_open: false,
        },
        wasapi_exclusive: false,
        audio_device_name: "默认音频输出设备".into(),
        ..SettingsPageModel::default()
    };

    let shell_playback = ShellPlaybackState {
        track_id: Some(active_track.id.clone()),
        title: active_track.title.clone(),
        artist: active_track.artist.clone(),
        album: active_track.album.clone(),
        cover_url: active_track.cover_url.clone(),
        is_playing: false,
        is_buffering: false,
        is_live: false,
        is_radio: false,
        stream_title: None,
        is_favorite: false,
        artist_credits: Vec::new(),
        favorite_supported: true,
        position_sec: 7.0,
        duration_sec: active_track.duration_sec,
        volume: 0.72,
        muted: false,
        play_mode: PlayModeKind::ListLoop,
        desktop_lyrics_on: false,
        attached_lyric_mode: false,
        attached_lyric_line: Some("Night breeze drifts across the quiet coastal tide".into()),
        spectrum: compute_synthetic_visualizer(7.0).spectrum_bins,
        waveform: compute_synthetic_visualizer(7.0).waveform_samples,
        waveform_peaks: Vec::new(),
    };

    let shell_queue = QueueDrawerState {
        open: false,
        queue_id: "default".into(),
        revision: 1,
        total: tracks.len(),
        current_index: Some(SEED_ACTIVE_TRACK_INDEX),
        selected_entry_id: Some(format!("q-{SEED_ACTIVE_TRACK_INDEX}")),
        can_undo: false,
        undo_label: None,
        busy: false,
        error: None,
        rows: tracks
            .iter()
            .enumerate()
            .map(|(idx, tr)| QueueRowViewModel {
                unavailable: false,
                index: idx,
                track_id: tr.id.clone(),
                queue_entry_id: format!("q-{idx}"),
                title: tr.title.clone(),
                artist: tr.artist.clone(),
                cover_url: tr.cover_url.clone(),
            })
            .collect(),
    };

    let shell_hifi = HifiPanelState {
        signal: Default::default(),
        dsp: Default::default(),
        output: Default::default(),
        source_label: "本地库".into(),
        cover_color: None,
        use_cover_theme: true,
        source_tier: "HI-RES".into(),
        playback_rate: 1.,
        sleep_timer: None,
        sleep_default_minutes: 30,
        tools_enabled: false,
        open: false,
        width_px: 388.0,
        active_tab: HifiPanelTab::SignalPath,
        exclusive_mode: false,
        output_released: false,
        sample_rate_hz: 96_000,
        bit_depth: 24,
        bitrate_kbps: 2116,
        codec: "FLAC".into(),
        output_backend: "WASAPI Shared".into(),
        output_device: "默认音频输出设备".into(),
        output_chain_summary: "96.0 kHz -> 32-bit Float -> WASAPI".into(),
        output_latency_text: "12.0 ms".into(),
        gapless_active: true,
        dsp_active: false,
        replay_gain_mode: "Off".into(),
        chips: vec![
            HifiStatusChip {
                label: "Hi-Res 96k/24b".into(),
                tone: HifiStatusTone::Success,
                tooltip: None,
            },
            HifiStatusChip {
                label: "Direct 直通".into(),
                tone: HifiStatusTone::Success,
                tooltip: None,
            },
            HifiStatusChip {
                label: "Gapless".into(),
                tone: HifiStatusTone::Muted,
                tooltip: None,
            },
        ],
    };

    let mini_player_snapshot = MiniPlayerStateSnapshot {
        locale: twilight_core::AppLocale::ZhCn,
        captured_at_ms: Some(1_000),
        track: Some(MiniPlayerTrackSnapshot {
            id: active_track.id.clone(),
            title: active_track.title.clone(),
            artist: active_track.artist.clone(),
            album: active_track.album.clone(),
            album_artist: active_track.artist.clone(),
            track_number: 1,
            cover: active_track.cover_url.clone(),
            format: Some("flac".into()),
            sample_rate: Some(96_000),
            bit_depth: Some(24),
            cover_source: Some("tour-seed".into()),
        }),
        is_playing: false,
        is_loading: false,
        is_live: false,
        current_time: 7.0,
        duration: active_track.duration_sec,
        playback_rate: 1.0,
        volume: 0.72,
        play_mode: MiniPlayerPlayMode::ListLoop,
        favorite_available: true,
        favorite_liked: false,
        favorite_loading: false,
        dominant_color: "#2b59c3".into(),
        queue_index: SEED_ACTIVE_TRACK_INDEX as isize,
        queue_length: tracks.len(),
    }
    .normalized();

    let desktop_lyrics_session = DesktopLyricsSession {
        session_id: "tour-lyrics".into(),
        content_revision: 1,
        track: Some(DesktopLyricsTrackSummary {
            id: active_track.id.clone(),
            title: active_track.title.clone(),
            artist: active_track.artist.clone(),
        }),
        status: DesktopLyricsStatus::Ready,
        lyric_offset_ms: 0,
        lines: vec![
            DesktopLyricsLine {
                id: "dl-0".into(),
                start_ms: Some(500),
                end_ms: Some(4_800),
                text: "Beneath the lanterns by the quiet bay".into(),
                translation: Some("静谧港湾的灯火之下".into()),
                romanization: None,
                words: vec![],
            },
            DesktopLyricsLine {
                id: "dl-1".into(),
                start_ms: Some(5_000),
                end_ms: Some(11_200),
                text: "Night breeze drifts across the quiet coastal tide".into(),
                translation: Some("夜风拂过安静的海岸线".into()),
                romanization: None,
                words: vec![
                    DesktopLyricsWord {
                        text: "Night breeze ".into(),
                        start_ms: 5_000,
                        end_ms: 6_400,
                    },
                    DesktopLyricsWord {
                        text: "drifts across ".into(),
                        start_ms: 6_400,
                        end_ms: 8_100,
                    },
                    DesktopLyricsWord {
                        text: "the quiet ".into(),
                        start_ms: 8_100,
                        end_ms: 9_600,
                    },
                    DesktopLyricsWord {
                        text: "coastal tide".into(),
                        start_ms: 9_600,
                        end_ms: 11_200,
                    },
                ],
            },
            DesktopLyricsLine {
                id: "dl-2".into(),
                start_ms: Some(11_600),
                end_ms: Some(17_800),
                text: "Every note traces echoes through the silver sky".into(),
                translation: Some("每颗音符在银色夜空留下回响".into()),
                romanization: None,
                words: vec![],
            },
        ],
    };

    let desktop_lyrics_clock = DesktopLyricsClockSnapshot {
        sequence: 1,
        epoch: 1,
        position_ms: 7_400.0,
        duration_ms: active_track.duration_sec * 1000.0,
        rate: 1.0,
        state: DesktopLyricsTransportState::Paused,
        captured_at_ms: 1_000,
    };

    let dynamic_island_lyrics = DynamicIslandLyricsPayload {
        track_id: Some(active_track.id.clone()),
        lines: vec![
            DynamicIslandLyricLine {
                time: Some(5.0),
                original: "Night breeze drifts across the quiet coastal tide".into(),
                translation: Some("夜风拂过安静的海岸线".into()),
                romanization: None,
            },
            DynamicIslandLyricLine {
                time: Some(11.6),
                original: "Every note traces echoes through the silver sky".into(),
                translation: Some("每颗音符在银色夜空留下回响".into()),
                romanization: None,
            },
        ],
    };

    SeededStateBundle {
        local_pages,
        playing_music,
        dialogs,
        streaming,
        login,
        radio_podcast,
        network_sources,
        zones,
        plugins,
        rhine_archive,
        dsp_workspace,
        appearance_workspace,
        settings_workspace,
        shell_playback,
        shell_queue,
        shell_hifi,
        mini_player_snapshot,
        desktop_lyrics_session,
        desktop_lyrics_clock,
        dynamic_island_lyrics,
    }
}
