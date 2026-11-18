use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use twilight_core::{
    CommandPaletteContext, CommandPaletteGroup, CoreRuntimeInfo, HomePageMode, PlaybackOrderMode,
    RecentScope,
};
use twilight_gpu_fx::lyric_fx::{
    LyricDirection, LyricVoiceRole, blur_px_for_distance, resolve_cascade_speed_factor,
};
use twilight_theme::ThemeMode;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::compute_virtual_table_range;

use twilight_pages::dialogs::{
    ALL_MODAL_DIALOG_KINDS, DialogKind, DialogsAction, DialogsActions, DialogsHostView,
    DialogsViewModel, query_command_palette,
};
use twilight_pages::local_pages::{
    AlbumSummaryItem, HomeVariant, LibraryTrackItem, LocalPageRoute, LocalPagesAction,
    LocalPagesActions, LocalPagesView, LocalPagesViewModel, SONG_LIST_OVERSCAN_ROWS,
    SONG_LIST_ROW_HEIGHT_PX, SelectionLeaseManager, resolve_home_variant,
};
use twilight_pages::playing_music::{
    AudioVisualizerSnapshot, LYRICS_APPEARANCE_SCHEMA_VERSION, LyricLineModel, LyricPlayheadState,
    LyricVoiceLane, LyricVoiceLayerModel, LyricWordItem, LyricsAppearanceSettings,
    MV_CINEMA_KARAOKE_STROKE_PX, PlayingMusicAction, PlayingMusicActions,
    PlayingMusicStageController, PlayingMusicView, PlayingMusicViewModel, VISUALIZER_BAR_COUNT,
    advance_lyric_playhead, build_lyric_timeline, compute_log_spectrum_bars,
    compute_word_karaoke_metrics, find_lyric_interlude, resolve_lyric_voices,
};
use twilight_pages::{NavigationRoute, build_default_shell};

#[test]
fn preserves_m0_navigation_routes_and_default_shell() {
    let runtime = CoreRuntimeInfo::default();
    let shell = build_default_shell(&runtime);
    assert_eq!(shell.metrics.sidebar_width, gpui::px(240.0));
    assert_eq!(NavigationRoute::PlayingMusic.title(), "Now Playing");
    assert_eq!(NavigationRoute::Library.title(), "Library");
    assert_eq!(NavigationRoute::ThemeStudio.title(), "Theme Studio");
}

#[test]
fn lyrics_appearance_v6_normalizes_all_bounds_and_cascade_speed() {
    let mut cfg = LyricsAppearanceSettings {
        schema_version: 2,
        font_size: 4.0,
        font_weight: 120,
        line_height: 9.0,
        inactive_opacity: 2.0,
        cover_gap: 300.0,
        lyrics_max_width: 9999.0,
        lyrics_offset_x: -999.0,
        cover_size: 20.0,
        cover_radius: 128.0,
        anchor_position: 0.99,
        translation_spacing: -5.0,
        scale_intensity: 250.0,
        blur_intensity: -10.0,
        cascade_speed: 200.0,
        ..Default::default()
    };
    cfg.styles.normal.font_size = 90.0;
    cfg.styles.active.font_weight = 999;
    cfg.styles.harmony.letter_spacing = 2.0;
    cfg.styles.translation.opacity = 1.0;
    cfg.styles.romanization.background_opacity = 500.0;
    cfg.styles.active.highlight_intensity = -30.0;

    cfg.normalize();

    assert_eq!(cfg.schema_version, LYRICS_APPEARANCE_SCHEMA_VERSION);
    assert_eq!(cfg.font_size, 12.0);
    assert_eq!(cfg.font_weight, 300);
    assert_eq!(cfg.line_height, 2.8);
    assert_eq!(cfg.inactive_opacity, 10.0);
    assert_eq!(cfg.cover_gap, 160.0);
    assert_eq!(cfg.lyrics_max_width, 1200.0);
    assert_eq!(cfg.lyrics_offset_x, -400.0);
    assert_eq!(cfg.cover_size, 60.0);
    assert_eq!(cfg.cover_radius, 64.0);
    assert_eq!(cfg.anchor_position, 0.85);
    assert_eq!(cfg.translation_spacing, 0.0);
    assert_eq!(cfg.scale_intensity, 100.0);
    assert_eq!(cfg.blur_intensity, 0.0);
    assert_eq!(cfg.cascade_speed, 100.0);
    assert_eq!(cfg.styles.normal.font_size, 48.0);
    assert_eq!(cfg.styles.active.font_weight, 900);
    assert_eq!(cfg.styles.harmony.letter_spacing, 0.4);
    assert_eq!(cfg.styles.translation.opacity, 10.0);
    assert_eq!(cfg.styles.romanization.background_opacity, 100.0);
    assert_eq!(cfg.styles.active.highlight_intensity, 0.0);

    assert!((resolve_cascade_speed_factor(0.0) - 2.0).abs() < 1e-6);
    assert!((resolve_cascade_speed_factor(50.0) - 1.0).abs() < 1e-6);
    assert!((resolve_cascade_speed_factor(100.0) - 0.5).abs() < 1e-6);
}

fn sample_lyric_lines() -> Vec<LyricLineModel> {
    vec![
        LyricLineModel {
            row_key: "l0".to_string(),
            start_sec: Some(6.0),
            end_sec: Some(9.0),
            timed: true,
            text: "First echoing line".to_string(),
            translation: Some("第一句歌词".to_string()),
            romanization: None,
            words: vec![
                LyricWordItem {
                    text: "First".to_string(),
                    start_sec: 6.0,
                    end_sec: 6.8,
                },
                LyricWordItem {
                    text: "echoing".to_string(),
                    start_sec: 6.8,
                    end_sec: 8.6, // 1800ms >= 1200ms held emphasis
                },
            ],
            voices: vec![],
        },
        LyricLineModel {
            row_key: "l1".to_string(),
            start_sec: Some(14.5), // 5.5s gap after 9.0s -> interlude >= 4.0s
            end_sec: None,
            timed: true,
            text: "After long interlude".to_string(),
            translation: None,
            romanization: None,
            words: vec![],
            voices: vec![],
        },
    ]
}

#[test]
fn amll_timeline_hysteresis_seek_and_interlude_detection() {
    let lines = sample_lyric_lines();
    let timeline = build_lyric_timeline(&lines);
    assert_eq!(timeline.len(), 2);
    assert_eq!(timeline[0].end_time, Some(8.6)); // driven by max word end (8.6s)
    assert_eq!(timeline[1].end_time, Some(18.5)); // 14.5 + 4.0s trailing fallback

    let init = LyricPlayheadState::default();
    let pre_intro = find_lyric_interlude(&timeline, &init, 0.5).expect("pre-intro interlude");
    assert_eq!(pre_intro.after_index, -2);

    // At 1.5s, gap to 6.0s - 0.25s lead out = 5.75s - 1.52s = 4.23s >= 4.0s.
    let intro_still_valid = find_lyric_interlude(&timeline, &init, 1.5);
    assert!(intro_still_valid.is_some());
    // At 3.0s, gap to 5.75s is only 2.73s < 4.0s -> hidden.
    assert!(find_lyric_interlude(&timeline, &init, 3.0).is_none());

    // Enter line 0 at 6.5s.
    let (ph1, changed) = advance_lyric_playhead(&timeline, &init, 6.5, false);
    assert!(!changed); // initial anchor starts at 0
    assert!(ph1.hot.contains(&0));
    assert!(ph1.buffered.contains(&0));
    assert_eq!(ph1.scroll_to_index, 0);

    // Clear buffered after line 0 ends (8.6s) so interlude between line 0 and line 1 is detected.
    let (ph2, _) = advance_lyric_playhead(&timeline, &ph1, 9.2, false);
    assert!(ph2.buffered.is_empty());
    let mid_interlude = find_lyric_interlude(&timeline, &ph2, 9.5).expect("mid-song interlude");
    assert_eq!(mid_interlude.after_index, 0);
    assert!(mid_interlude.end - mid_interlude.start >= 4.0);

    // Entering line 1 naturally shifts anchor from 0 -> 1.
    let (ph3, line1_changed) = advance_lyric_playhead(&timeline, &ph2, 15.0, false);
    assert!(line1_changed);
    assert_eq!(ph3.scroll_to_index, 1);
    assert!(ph3.hot.contains(&1));

    // Seek directly back into line 0 re-anchors immediately.
    let (ph_seek, seek_changed) = advance_lyric_playhead(&timeline, &ph3, 6.5, true);
    assert!(seek_changed);
    assert_eq!(ph_seek.scroll_to_index, 0);
    assert!(ph_seek.hot.contains(&0));
}

#[test]
fn amll_duet_lanes_background_harmony_and_stage_springs() {
    let duet_line = LyricLineModel {
        row_key: "duet".to_string(),
        start_sec: Some(20.0),
        end_sec: Some(25.0),
        timed: true,
        text: "Duet Lead A / Lead B".to_string(),
        translation: None,
        romanization: None,
        words: vec![],
        voices: vec![
            LyricVoiceLayerModel {
                voice_key: "v1".to_string(),
                role: LyricVoiceRole::Lead,
                lane: LyricVoiceLane::Start,
                start_sec: Some(20.0),
                end_sec: Some(24.0),
                text: "Lead A".to_string(),
                words: vec![],
                translation: None,
                romanization: None,
            },
            LyricVoiceLayerModel {
                voice_key: "v2".to_string(),
                role: LyricVoiceRole::Lead,
                lane: LyricVoiceLane::End,
                start_sec: Some(20.15),
                end_sec: Some(24.5),
                text: "Lead B".to_string(),
                words: vec![],
                translation: None,
                romanization: None,
            },
            LyricVoiceLayerModel {
                voice_key: "bg".to_string(),
                role: LyricVoiceRole::Background,
                lane: LyricVoiceLane::Center,
                start_sec: Some(21.0),
                end_sec: Some(25.0),
                text: "(harmony)".to_string(),
                words: vec![],
                translation: None,
                romanization: None,
            },
        ],
    };

    let ltr = resolve_lyric_voices(&duet_line, LyricDirection::Ltr, None);
    assert!(ltr.has_duet);
    assert!(ltr.has_background);
    assert_eq!(ltr.start_lane.len(), 1);
    assert_eq!(ltr.end_lane.len(), 1);
    assert_eq!(ltr.start_lane[0].voice_key, "v1");

    let rtl = resolve_lyric_voices(&duet_line, LyricDirection::Rtl, None);
    assert!(rtl.has_duet);
    assert_eq!(rtl.start_lane[0].voice_key, "v2");
    assert_eq!(rtl.end_lane[0].voice_key, "v1");

    // Staggered sibling duet within 0.2s promotes single lead to Start lane.
    let single = &sample_lyric_lines()[0];
    let staggered = resolve_lyric_voices(single, LyricDirection::Ltr, Some(6.18));
    assert_eq!(staggered.start_lane.len(), 1);

    // Karaoke metrics + held-word emphasis >=1200ms + visualizer log bars.
    let metrics = compute_word_karaoke_metrics(&single.words, 7.7, 9.0);
    assert_eq!(metrics.len(), 2);
    assert_eq!(metrics[0].0, 1.0);
    assert!(!metrics[0].1);
    assert!((metrics[1].0 - 0.5).abs() < 1e-6);
    assert!(metrics[1].1);

    let mut bins = vec![0.0_f32; 4096];
    bins[128] = 0.75;
    let bars = compute_log_spectrum_bars(&bins, 48_000, VISUALIZER_BAR_COUNT);
    assert_eq!(bars.len(), VISUALIZER_BAR_COUNT);
    assert!(bars.iter().any(|&v| (v - 0.75).abs() < 1e-5));

    // Stage controller + PlayingMusicView smoke instantiation.
    let mut ctrl = PlayingMusicStageController::default();
    let model = PlayingMusicViewModel {
        position_sec: 6.5,
        duration_sec: 180.0,
        is_playing: true,
        order_mode: PlaybackOrderMode::ListLoop,
        lines: sample_lyric_lines(),
        visualizer: AudioVisualizerSnapshot {
            spectrum_bins: bins,
            ..Default::default()
        },
        ..Default::default()
    };
    let layout = ctrl.tick(&model, 1.0 / 60.0, true);
    assert_eq!(layout.lines.len(), 2);
    assert_eq!(ctrl.springs_pos_y.len(), 2);
    assert_eq!(ctrl.springs_scale.len(), 2);
    assert!(blur_px_for_distance(0, 1400.0, 1.0) < blur_px_for_distance(3, 1400.0, 1.0));
    assert!((MV_CINEMA_KARAOKE_STROKE_PX - 3.5).abs() < 1e-6);

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_c = Arc::clone(&recorded);
    let view = PlayingMusicView::new(
        model,
        PlayingMusicActions::with_handler(move |a| {
            rec_c.lock().unwrap().push(format!("{a:?}"));
        }),
    );
    view.actions.dispatch(&PlayingMusicAction::ToggleVisualizer);
    assert_eq!(recorded.lock().unwrap().len(), 1);
}

#[test]
fn home_variants_selection_lease_and_100k_virtual_song_list() {
    assert_eq!(
        resolve_home_variant(
            HomePageMode::Auto,
            0,
            BuiltInThemePresetId::TwilightEchoDefault
        ),
        HomeVariant::OnlineHome
    );
    assert_eq!(
        resolve_home_variant(
            HomePageMode::Streaming,
            500,
            BuiltInThemePresetId::ObsidianGlass
        ),
        HomeVariant::OnlineHome
    );
    assert_eq!(
        resolve_home_variant(
            HomePageMode::Auto,
            500,
            BuiltInThemePresetId::AuroraReference
        ),
        HomeVariant::ArchiveHome
    );
    assert_eq!(
        resolve_home_variant(
            HomePageMode::Local,
            500,
            BuiltInThemePresetId::ObsidianGlass
        ),
        HomeVariant::NightHarborHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Local, 500, BuiltInThemePresetId::PaperLight),
        HomeVariant::SoundFieldHome
    );
    assert_eq!(
        resolve_home_variant(
            HomePageMode::Local,
            500,
            BuiltInThemePresetId::TwilightEchoDefault
        ),
        HomeVariant::LocalHome
    );

    // Multi-select SelectionLeaseManager + revision invalidation + keyboard arrow stepping.
    let mut lease = SelectionLeaseManager::new(100_000, 1, 1);
    lease.select_single(10);
    assert_eq!(lease.selected_count(), 1);
    lease.step_cursor(5, true); // Shift + Down -> [10, 16)
    assert_eq!(lease.selected_count(), 6);
    assert!(lease.is_selected(15));
    lease.toggle_index(12); // splits [10, 12) + [13, 16)
    assert_eq!(lease.selected_count(), 5);
    assert!(!lease.is_selected(12));
    lease.toggle_index(12); // merges cleanly back to [10, 16)
    assert_eq!(lease.selected_ranges, vec![(10, 16)]);

    let prev_id = lease.lease_id;
    lease.sync_revision(100_000, 2, 1);
    assert!(lease.lease_id > prev_id);
    assert_eq!(lease.selected_count(), 0);

    lease.select_all();
    assert_eq!(lease.selected_count(), 100_000);

    // Virtual table window stays O(viewport) even at 100k items.
    let range = compute_virtual_table_range(
        100_000,
        0.0,
        600.0,
        0.0,
        SONG_LIST_ROW_HEIGHT_PX as f32,
        SONG_LIST_OVERSCAN_ROWS,
    );
    assert!(range.end - range.start < 40);
    assert!((range.total_height_px - (100_000.0 * SONG_LIST_ROW_HEIGHT_PX as f32)).abs() < 1.0);

    let view = LocalPagesView::new(
        LocalPagesViewModel {
            theme_mode: ThemeMode::Dark,
            route: LocalPageRoute::SongList,
            recent_scope: RecentScope::All,
            total_library_tracks: 1,
            tracks: vec![LibraryTrackItem {
                id: "t1".to_string(),
                title: "Echoes".to_string(),
                artist: "Artist".to_string(),
                album: "Album".to_string(),
                duration_sec: 215.0,
                cover_url: None,
                explicit: true,
                rating: 5,
                format_badge: "FLAC".to_string(),
                version_label: Some("Hi-Res".to_string()),
            }],
            albums: vec![AlbumSummaryItem {
                id: "a1".to_string(),
                title: "Album".to_string(),
                artist: "Artist".to_string(),
                release_date: Some("2026".to_string()),
                track_count: 1,
                cover_url: None,
                genre: Some("Electronic".to_string()),
                rating: 5,
            }],
            ..Default::default()
        },
        LocalPagesActions::default(),
    );
    view.actions.dispatch(&LocalPagesAction::PlayAllTracks);
}

#[test]
fn all_26_modal_dialogs_and_command_palette_work() {
    assert_eq!(ALL_MODAL_DIALOG_KINDS.len(), 26);
    let unique: HashSet<DialogKind> = ALL_MODAL_DIALOG_KINDS.iter().copied().collect();
    assert_eq!(unique.len(), 26);

    for kind in ALL_MODAL_DIALOG_KINDS {
        assert!(!kind.title().is_empty());
    }
    assert!(unique.contains(&DialogKind::ZoneCreate));
    assert!(unique.contains(&DialogKind::SyncGroupDissolve));

    let ctx = CommandPaletteContext {
        has_current_track: true,
        current_track_title: Some("Starlight".to_string()),
        playing: false,
        queue_len: 3,
        ..Default::default()
    };
    let cmd_only = query_command_palette(&ctx, &[], ">dsp");
    assert!(!cmd_only.is_empty());
    assert!(
        cmd_only
            .iter()
            .all(|a| a.group == CommandPaletteGroup::Operation)
    );

    // Pinyin initials query ("bf" -> 播放 / 上一首等 containing 播/放).
    let pinyin_hits = query_command_palette(&ctx, &[], "bf");
    assert!(!pinyin_hits.is_empty());

    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_c = Arc::clone(&recorded);
    let host = DialogsHostView::new(
        DialogsViewModel {
            active_dialog: Some(DialogKind::CommandPalette),
            task_center_open: true,
            experience_flyout_open: true,
            ..Default::default()
        },
        DialogsActions::with_handler(move |a| {
            rec_c.lock().unwrap().push(a.clone());
        }),
        Vec::new(),
        ctx,
    );
    host.actions
        .dispatch(&DialogsAction::ConfirmModal(DialogKind::CommandPalette));
    assert_eq!(recorded.lock().unwrap().len(), 1);
}
