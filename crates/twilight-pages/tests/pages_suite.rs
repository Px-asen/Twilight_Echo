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
fn library_duration_retains_seconds_and_source_unit_boundaries() {
    use twilight_pages::local_pages::format_library_duration;
    for (seconds, expected) in [
        (0.0, "0 分钟"),
        (90.0, "2 分钟"),
        (3599.0, "60 分钟"),
        (3600.0, "1.0 小时"),
        (12070.0, "3.4 小时"),
        (86400.0, "1.0 天"),
    ] {
        assert_eq!(format_library_duration(seconds), expected);
    }
}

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
                translation_words:vec![],romanization_words:vec![],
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
                translation_words:vec![],romanization_words:vec![],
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
                translation_words:vec![],romanization_words:vec![],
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
fn home_and_all_songs_follow_the_queue_even_outside_the_library_previews() {
    let track = |id: &str| LibraryTrackItem { id: id.into(), ..Default::default() };
    let mut model = LocalPagesViewModel {
        tracks: vec![track("first")],
        recent_tracks: vec![track("recent")],
        added_tracks: vec![track("new")],
        active_track_id: Some("current".into()),
        active_track: Some(track("current")),
        ..Default::default()
    };
    assert_eq!(model.featured_track().unwrap().id, "current");

    model.tracks.push(track("current"));
    model.active_track.as_mut().unwrap().cover_url = Some("updated.jpg".into());
    assert_eq!(model.featured_track().unwrap().cover_url.as_deref(), Some("updated.jpg"));

    model.active_track_id = Some("next".into());
    assert!(model.featured_track().is_none());
    model.active_track_id = Some("first".into());
    assert_eq!(model.featured_track(), model.tracks.first());
    model.active_track_id = None;
    assert_eq!(model.featured_track(), model.recent_tracks.first());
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
                rating_steps: Some(10),
                format_badge: "FLAC".to_string(),
                version_label: Some("Hi-Res".to_string()),
                ..Default::default()
            }],
            albums: vec![AlbumSummaryItem { compilation: false,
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
fn all_modal_dialogs_and_command_palette_work() {
    assert_eq!(ALL_MODAL_DIALOG_KINDS.len(), 28);
    let unique: HashSet<DialogKind> = ALL_MODAL_DIALOG_KINDS.iter().copied().collect();
    assert_eq!(unique.len(), 28);
    assert!(unique.contains(&DialogKind::PlaylistMigration));
    assert!(unique.contains(&DialogKind::MusicVersions));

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
#[test]
fn completed_context_action_clears_only_its_original_selection_intent() {
    use twilight_pages::local_pages::SelectionLeaseManager;
    let mut selection = SelectionLeaseManager::new(1007, 1, 1);
    selection.select_range_to(800);
    let captured = selection.lease_id;
    selection.select_single(4);
    selection.clear_if_lease(captured);
    assert_eq!(selection.selected_ranges, [(4, 5)]);
    selection.clear_if_lease(selection.lease_id);
    assert!(selection.selected_ranges.is_empty());
}

#[test]
fn m1a_analytics_clear_preview_and_domain_actions_work() {
    use twilight_pages::dialogs::analytics_clear::{AnalyticsClearModel, ClearPreset};
    use twilight_pages::local_pages::{
        AnalyticsAction, AnalyticsRankingsSort, AnalyticsRankingsTab, CurationAction,
        LibraryDetailSection, LocalPagesAction, LocalPagesActions, MaintenanceAction,
    };

    let mut clear = AnalyticsClearModel::default();
    clear.today_utc = "2026-11-22".into();
    clear.daily_totals.insert("2026-11-22".into(), 120.0);
    clear.daily_totals.insert("2026-11-10".into(), 600.0);
    clear
        .day_track_pairs
        .push(("2026-11-22".into(), "k1".into()));
    clear
        .day_track_pairs
        .push(("2026-11-10".into(), "k2".into()));
    clear.total_seconds_all = 720.0;
    clear.total_track_count = 2;

    clear.preset = ClearPreset::Today;
    let p_today = clear.preview();
    assert_eq!(p_today.day_count, 1);
    assert_eq!(p_today.track_count, 1);
    assert!((p_today.seconds - 120.0).abs() < 1e-6);

    clear.preset = ClearPreset::Custom;
    clear.custom_start = "2026-11-23".into();
    clear.custom_end = "2026-11-22".into();
    assert!(!clear.can_clear());
    assert!(clear.preview().validation_error.is_some());

    clear.preset = ClearPreset::All;
    let p_all = clear.preview();
    assert_eq!(p_all.day_count, 2);
    assert_eq!(p_all.track_count, 2);
    assert!(clear.can_clear());

    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_c = Arc::clone(&seen);
    let bus = LocalPagesActions::with_handler(move |a| {
        seen_c.lock().unwrap().push(a.clone());
    });
    bus.dispatch(&LocalPagesAction::Analytics(AnalyticsAction::SetRhythmRange(
        90,
    )));
    bus.dispatch(&LocalPagesAction::Analytics(
        AnalyticsAction::SetRankingsTab(AnalyticsRankingsTab::Artists),
    ));
    bus.dispatch(&LocalPagesAction::Analytics(
        AnalyticsAction::SetRankingsSort(AnalyticsRankingsSort::Plays),
    ));
    bus.dispatch(&LocalPagesAction::Curation(CurationAction::OpenSection(
        LibraryDetailSection::MusicFocus,
    )));
    bus.dispatch(&LocalPagesAction::Maintenance(MaintenanceAction::OpenInbox));
    bus.dispatch(&LocalPagesAction::RateTrack {
        track_id: "t1".into(),
        steps: Some(7),
        token: None,
    });
    assert_eq!(seen.lock().unwrap().len(), 6);
}

#[test]
fn analytics_empty_state_ignores_zero_activity_footprint_days_and_undated_clear_warning_renders() {
    use twilight_core::ListeningDayTotal;
    use twilight_pages::dialogs::analytics_clear::{AnalyticsClearModel, ClearPreset};
    use twilight_pages::dialogs::import_dialog::ImportDialogModel;
    use twilight_pages::dialogs::maintenance::MaintenanceDialogModel;
    use twilight_pages::dialogs::track_info::TrackInfoDialogModel;
    use twilight_pages::local_pages::{
        AnalyticsArtistItem, AnalyticsV2Model, CurationModel, LibraryDetailSection,
        ListeningAnalyticsModel, MaintenanceModel, analytics_has_history_data,
    };

    // 1. Empty AnalyticsV2Model with 365 zero-activity footprint days must evaluate has_data == false.
    let mut v2 = AnalyticsV2Model::default();
    let legacy = ListeningAnalyticsModel::default();
    v2.footprint_days = (0..365)
        .map(|idx| ListeningDayTotal {
            day_key: format!("2026-01-{:02}", (idx % 28) + 1),
            seconds: 0.0,
            plays: 0,
            skips: 0,
            completions: 0,
        })
        .collect();
    assert_eq!(v2.footprint_days.len(), 365);
    assert!(
        !analytics_has_history_data(&v2, &legacy),
        "365 zero-activity footprint days must render empty state"
    );

    // A single non-zero footprint day turns has_data == true.
    v2.footprint_days[100].seconds = 12.5;
    assert!(analytics_has_history_data(&v2, &legacy));
    v2.footprint_days[100].seconds = 0.0;
    assert!(!analytics_has_history_data(&v2, &legacy));

    // Zero-activity (skip-only) ranked artist must NOT exit the empty state.
    v2.ranked_artists.push(AnalyticsArtistItem {
        id: "a1".into(),
        name: "Echo Quartet".into(),
        seconds: 0.0,
        plays: 0,
        ..Default::default()
    });
    assert!(
        !analytics_has_history_data(&v2, &legacy),
        "zero-activity ranked artist must stay in empty state"
    );

    // An artist with plays > 0 or seconds > 0 turns has_data == true.
    v2.ranked_artists[0].plays = 1;
    assert!(analytics_has_history_data(&v2, &legacy));
    v2.ranked_artists[0].plays = 0;
    v2.ranked_artists[0].seconds = 3.5;
    assert!(analytics_has_history_data(&v2, &legacy));

    // 2. Undated-only DB preview: Days7 has 0 dated days/tracks/seconds yet must render undated warning.
    let mut undated = AnalyticsClearModel::default();
    undated.today_utc = "2026-11-22".into();
    undated.preset = ClearPreset::Days7;
    undated.total_seconds_all = 800.0;
    undated.total_track_count = 2;
    undated.has_undated_tracks = true;
    let p7 = undated.preview();
    assert_eq!(p7.day_count, 0);
    assert_eq!(p7.track_count, 0);
    assert_eq!(p7.seconds, 0.0);
    assert!(p7.show_undated_warning);
    assert!(p7.should_render_undated_warning());
    assert!(!undated.can_clear());

    // Switching to All clears the undated tracks and suppresses the partial-range warning.
    undated.preset = ClearPreset::All;
    let p_all = undated.preview();
    assert_eq!(p_all.day_count, 0);
    assert_eq!(p_all.track_count, 2);
    assert!((p_all.seconds - 800.0).abs() < 1e-6);
    assert!(!p_all.show_undated_warning);
    assert!(!p_all.should_render_undated_warning());
    assert!(undated.can_clear());

    // Invalid custom range suppresses the undated warning banner.
    undated.preset = ClearPreset::Custom;
    undated.custom_start = "2026-11-25".into();
    undated.custom_end = "2026-11-22".into();
    let p_bad = undated.preview();
    assert!(p_bad.validation_error.is_some());
    assert!(!p_bad.should_render_undated_warning());

    // 3. Zero-second play row in day_track_pairs counts consistently as 1 active day.
    let mut zero_sec_play = AnalyticsClearModel::default();
    zero_sec_play.today_utc = "2026-11-22".into();
    zero_sec_play.preset = ClearPreset::Today;
    zero_sec_play
        .day_track_pairs
        .push(("2026-11-22".into(), "k-zero".into()));
    let p_zero = zero_sec_play.preview();
    assert_eq!(p_zero.day_count, 1);
    assert_eq!(p_zero.track_count, 1);
    assert!(zero_sec_play.can_clear());

    // 4. Pre-split M1b / M1c contract smoke checks.
    let mut lp_model = LocalPagesViewModel::default();
    lp_model.detail_section = LibraryDetailSection::LibraryMaintenance;
    lp_model.curation = CurationModel::default();
    lp_model.maintenance = MaintenanceModel::default();
    assert_eq!(
        lp_model.detail_section,
        LibraryDetailSection::LibraryMaintenance
    );

    let dlg = DialogsViewModel {
        track_info: TrackInfoDialogModel::default(),
        import_dialog: ImportDialogModel::default(),
        maintenance: MaintenanceDialogModel::default(),
        ..Default::default()
    };
    assert_eq!(dlg.track_info.active_tab, 0);
    assert!(!dlg.import_dialog.scanning);
    assert!(!dlg.maintenance.loudness_running);
}
