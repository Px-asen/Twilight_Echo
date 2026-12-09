//! Automated visual-tour metadata, DIB RGBA encoding, launch-mode CLI parsing,
//! and full 18-page / 26-modal / 7-preset / companion coverage assertions for `twilight-app`.

#[cfg(feature = "full")]
use std::collections::BTreeSet;
#[cfg(feature = "full")]
use std::fs;
#[cfg(feature = "full")]
use std::time::{SystemTime, UNIX_EPOCH};

use twilight_app::capture::{bgra_to_rgba_pixels, validate_non_blank_rgba};

#[cfg(feature = "full")]
use twilight_app::screenshot_tour::{
    AppLaunchMode, TOUR_SCENES, TourCaptureTarget, parse_launch_mode_from_args,
};
#[cfg(feature = "full")]
use twilight_app::seed::{
    TourCoverAssets, build_navigation_entries, build_palette_pages, build_seeded_state_bundle,
};
#[cfg(feature = "full")]
use twilight_pages::dialogs::ALL_MODAL_DIALOG_KINDS;
#[cfg(feature = "full")]
use twilight_theme::BUILT_IN_THEME_PRESET_IDS;
#[cfg(feature = "full")]
use twilight_ui::workspaces::{
    ALL_APPEARANCE_PARTS, ALL_SETTINGS_SECTIONS, DSP_NODE_CATALOG, compute_composite_response,
};

#[test]
fn capture_bgra_conversion_and_non_blank_validation() {
    // Opaque RGBX-like DIB frame (all alpha bytes zero -> auto-upgraded to 255)
    let bgra = vec![240, 120, 30, 0, 10, 20, 30, 0];
    let (rgba, upgraded) = bgra_to_rgba_pixels(&bgra);
    assert!(upgraded);
    assert_eq!(rgba, vec![30, 120, 240, 255, 30, 20, 10, 255]);
    let stats = validate_non_blank_rgba(&rgba, 2, 1, upgraded).expect("non-blank check");
    assert_eq!(stats.non_black_pixels, 2);
    assert_eq!(stats.non_zero_alpha_pixels, 2);

    // Mixed transparent corner + opaque foreground -> preserves exact alpha values
    let mixed = vec![0, 0, 0, 0, 100, 150, 200, 220];
    let (mixed_rgba, upgraded_mixed) = bgra_to_rgba_pixels(&mixed);
    assert!(!upgraded_mixed);
    assert_eq!(mixed_rgba, vec![0, 0, 0, 0, 200, 150, 100, 220]);

    // All-black capture must fail validation cleanly
    let blank = vec![0u8; 4 * 4];
    let (blank_rgba, blank_up) = bgra_to_rgba_pixels(&blank);
    assert!(!blank_up);
    assert!(validate_non_blank_rgba(&blank_rgba, 2, 2, blank_up).is_err());
}

#[cfg(feature = "full")]
#[test]
fn tour_scenes_list_covers_all_32_expected_filenames_and_targets() {
    let expected = [
        "01_home_dark.png",
        "02_home_light.png",
        "03_home_sidebar_open.png",
        "04_song_list_table.png",
        "05_albums_grid.png",
        "06_artists.png",
        "07_playing_music_lyrics.png",
        "08_hifi_drawer.png",
        "09_queue_drawer.png",
        "10_dsp_rack.png",
        "11_equalizer.png",
        "12_appearance_adjust.png",
        "13_theme_studio.png",
        "14_theme_workshop.png",
        "15_settings.png",
        "16_plugins.png",
        "17_streaming_home.png",
        "18_network_sources.png",
        "19_radio_podcast.png",
        "20_zones.png",
        "21_analytics.png",
        "22_preset_aurora.png",
        "23_preset_obsidian.png",
        "24_preset_paper.png",
        "25_preset_neon.png",
        "26_preset_studio.png",
        "27_preset_zen.png",
        "28_command_palette.png",
        "29_import_dialog.png",
        "30_mini_player.png",
        "31_desktop_lyrics.png",
        "32_dynamic_island.png",
    ];

    assert_eq!(TOUR_SCENES.len(), expected.len());
    let mut seen = BTreeSet::new();
    for (spec, want) in TOUR_SCENES.iter().zip(expected.iter()) {
        assert_eq!(spec.filename, *want);
        assert!(seen.insert(spec.filename));
    }

    assert_eq!(TOUR_SCENES[29].target, TourCaptureTarget::MiniPlayerWindow);
    assert_eq!(
        TOUR_SCENES[30].target,
        TourCaptureTarget::DesktopLyricsWindow
    );
    assert_eq!(
        TOUR_SCENES[31].target,
        TourCaptureTarget::DynamicIslandWindow
    );
}

#[cfg(feature = "full")]
#[test]
fn parse_launch_mode_handles_interactive_and_screenshot_tour_flags() {
    let interactive = parse_launch_mode_from_args(["twilight-echo-gpui.exe"]).unwrap();
    assert_eq!(interactive, AppLaunchMode::InteractiveDesktop);

    let split_flag = parse_launch_mode_from_args([
        "twilight-echo-gpui.exe",
        "--screenshot-tour",
        "C:/tmp/shots",
    ])
    .unwrap();
    assert_eq!(
        split_flag,
        AppLaunchMode::ScreenshotTour {
            out_dir: "C:/tmp/shots".into()
        }
    );

    let eq_flag =
        parse_launch_mode_from_args(["twilight-echo-gpui.exe", "--screenshot-tour=D:\\out\\gpui"])
            .unwrap();
    assert_eq!(
        eq_flag,
        AppLaunchMode::ScreenshotTour {
            out_dir: "D:\\out\\gpui".into()
        }
    );

    assert!(parse_launch_mode_from_args(["twilight-echo-gpui.exe", "--screenshot-tour"]).is_err());
    assert!(parse_launch_mode_from_args(["twilight-echo-gpui.exe", "--screenshot-tour="]).is_err());
}

#[cfg(feature = "full")]
#[test]
fn seeded_bundle_and_canonical_routes_and_modals_are_complete() {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let temp_dir = std::env::temp_dir().join(format!("twilight-app-parity-{ts}"));
    let covers = TourCoverAssets::generate_in(&temp_dir).expect("generate demo covers");
    assert!(covers.blue_uri.starts_with("data:image/png;base64,"));
    assert!(covers.cyan_uri.starts_with("data:image/png;base64,"));
    assert!(covers.amber_uri.starts_with("data:image/png;base64,"));
    assert!(covers.emerald_uri.starts_with("data:image/png;base64,"));
    assert!(covers.purple_uri.starts_with("data:image/png;base64,"));
    assert!(covers.crimson_uri.starts_with("data:image/png;base64,"));
    assert!(temp_dir.join("cover_vinyl_blue_v2.png").is_file());
    assert!(temp_dir.join("cover_vinyl_cyan_v2.png").is_file());
    assert!(temp_dir.join("cover_vinyl_amber_v2.png").is_file());
    assert!(temp_dir.join("cover_vinyl_emerald_v2.png").is_file());
    assert!(temp_dir.join("cover_vinyl_purple_v2.png").is_file());
    assert!(temp_dir.join("cover_vinyl_crimson_v2.png").is_file());

    let bundle = build_seeded_state_bundle(&covers);
    assert_eq!(bundle.local_pages.tracks.len(), 12);
    assert_eq!(bundle.local_pages.albums.len(), 12);
    assert_eq!(bundle.local_pages.artists.len(), 12);
    assert!(!bundle.playing_music.lines.is_empty());
    assert!(!bundle.streaming.daily_tracks.is_empty());
    assert!(bundle.network_sources.profiles.is_empty());
    assert!(!bundle.radio_podcast.directory_results.is_empty());
    assert!(!bundle.zones.zones.is_empty());
    assert!(!bundle.plugins.installed.is_empty());

    let nav_entries = build_navigation_entries();
    // The Electron sidebar has these 16 built-ins; Zones is a palette target, not an extra sidebar item.
    let mut actual: Vec<_> = nav_entries.iter().map(|n| n.id.as_str()).collect();
    let mut expected = [
        "local-home",
        "streaming-home",
        "discover",
        "library",
        "cloud",
        "allSongs",
        "albums",
        "artists",
        "playlists",
        "folders",
        "genres",
        "search",
        "recent",
        "analytics",
        "radio",
        "network",
    ];
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    assert!(build_palette_pages().len() >= 17);
    assert_eq!(ALL_MODAL_DIALOG_KINDS.len(), 28);
    assert_eq!(BUILT_IN_THEME_PRESET_IDS.len(), 7);
    assert_eq!(ALL_SETTINGS_SECTIONS.len(), 12);
    assert_eq!(DSP_NODE_CATALOG.len(), 17);
    assert_eq!(ALL_APPEARANCE_PARTS.len(), 11);

    let eq_pts = compute_composite_response(
        &bundle.dsp_workspace.eq_bands,
        bundle.dsp_workspace.eq_preamp_db,
        bundle.dsp_workspace.eq_mode,
        bundle.dsp_workspace.eq_sample_rate_hz,
        64,
    );
    assert_eq!(eq_pts.len(), 64);

    let _ = fs::remove_dir_all(&temp_dir);
}
