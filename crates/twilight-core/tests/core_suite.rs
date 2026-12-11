use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use notify::Event;
use notify::event::{CreateKind, EventKind, Flag, ModifyKind, RemoveKind};
use rusqlite::{Connection, OpenFlags, params};
use tae::Engine;
use tae::dsp::AuditionBranch;
use tae::types::{
    AudioProcessingSettings, DspGraphConfig, DspNode, DspNodeType, VisualizationOptions,
};
use tempfile::TempDir;
use twilight_core::navigation::{build_navigation_pages_for, builtin_navigation_pages_for};
use twilight_core::{
    AppCore, AppCorePaths, AppLocale, AppSettings, BackStack, CommandPaletteContext,
    CommandPaletteGroup, CommandPaletteRegistry, CoreRuntimeInfo, HistoryCommandRouter,
    HistoryDirection, LanguagePreference, LibraryScanner, LibraryWatcherService,
    ListeningEventInput, ListeningStatsService, LyricsSessionController,
    MAX_BATCHED_WATCH_EVENTS_PER_ROOT, MessageArg, MotionPreference, NativeAudioStack,
    NavigationController, NavigationOverlay, NavigationPagePreferences, NavigationPageTarget,
    NavigationSessionDocument, PeriodTrendDirection, PlaybackClockRejectReason,
    PlaybackClockSample, PlaybackClockTransition, PlaybackCoordinator, PlaybackOrderMode,
    PlaybackResumeMode, PlaybackSampleSource, PlaybackTransportState, PlaybackWorkspacePersistence,
    PreviousButtonAction, RecentScope, SacdIsoProbe, SacdIsoSubTrack, ScanMode, ScanOptions,
    SettingsStore, SidebarGroupId, SleepTimerAction, SleepTimerController, SleepTimerMode,
    SleepTimerSettings, StreamingPageTab, TrackActivationMode, TrackLyricsRequest, Translator,
    WatchChangeKind, all_canonical_navigation_targets, build_navigation_pages,
    build_sidebar_entries, build_tae_queue_item, builtin_navigation_pages,
    create_navigation_page_draft,
    filter_command_palette_actions, format_message, is_listening_stats_day,
    is_navigation_page_visible, match_system_locale, message_keys, move_navigation_page,
    order_navigation_pages, parse_sacd_iso_metadata_json, resolve_locale, sidebar_group_id,
    translate, translate_or_default, translate_with, utc_day_key_from_epoch_ms,
};
use twilight_db::TwilightDb;
use twilight_db::library::{LibraryPagedReader, LibraryQuery, LibrarySort, query_window_snapshot};
use twilight_db::personal::PreferenceState;
use twilight_db::queue::QueueInsertItem;
use twilight_media::lyrics::{
    LyricLayerSourceSelection, LyricSource, LyricSourcePreference, LyricTrackOverride,
};
use twilight_theme::ThemeMode;

fn write_test_wav(path: &Path, duration_seconds: f64) {
    let sample_rate = 44_100u32;
    let channels = 2u16;
    let bits_per_sample = 16u16;
    let frames = ((duration_seconds.max(0.1)) * f64::from(sample_rate)).round() as u32;
    let data_bytes = frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let riff_size = 36 + data_bytes;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut f = File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&riff_size.to_le_bytes()).unwrap();
    f.write_all(b"WAVE").unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&channels.to_le_bytes()).unwrap();
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    f.write_all(&byte_rate.to_le_bytes()).unwrap();
    f.write_all(&block_align.to_le_bytes()).unwrap();
    f.write_all(&bits_per_sample.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();
    let mut pcm = Vec::with_capacity(data_bytes as usize);
    for i in 0..frames {
        let phase = 2.0 * std::f64::consts::PI * 440.0 * (f64::from(i) / f64::from(sample_rate));
        let sample = (phase.sin() * 8_000.0).round() as i16;
        let bytes = sample.to_le_bytes();
        pcm.extend_from_slice(&bytes);
        pcm.extend_from_slice(&bytes);
    }
    f.write_all(&pcm).unwrap();
    f.flush().unwrap();
}

struct MockSacdProbe;

impl SacdIsoProbe for MockSacdProbe {
    fn probe_iso(&self, iso_path: &Path) -> Vec<SacdIsoSubTrack> {
        if iso_path.extension().and_then(|s| s.to_str()) == Some("iso") {
            vec![SacdIsoSubTrack {
                track_number: 1,
                disc_number: Some(1),
                sub_track: "2ch:1".to_string(),
                source_uri: Some(format!("{}?area=2ch&track=1", iso_path.to_string_lossy())),
                title: "DSD Nocturne".to_string(),
                artist: "Rhine Quartet".to_string(),
                album: "Sacred Masters".to_string(),
                album_artist: Some("Rhine Quartet".to_string()),
                genre: Some("Classical".to_string()),
                year: Some("2024".to_string()),
                duration_seconds: 185.0,
                sample_rate: Some(2_822_400),
                bit_depth: Some(1),
                codec: "SACD ISO".to_string(),
            }]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn i18n_catalog_parity_formatting_and_locale_resolution() {
    let zh_keys: HashSet<&str> = message_keys(AppLocale::ZhCn).into_iter().collect();
    let en_keys: HashSet<&str> = message_keys(AppLocale::EnUs).into_iter().collect();
    assert_eq!(zh_keys.len(), 499);
    assert_eq!(en_keys.len(), 499);
    assert_eq!(zh_keys, en_keys);

    assert_eq!(match_system_locale("zh-Hans-CN"), Some(AppLocale::ZhCn));
    assert_eq!(match_system_locale("en_GB"), Some(AppLocale::EnUs));
    assert_eq!(match_system_locale("ja-JP"), None);

    assert_eq!(
        resolve_locale(LanguagePreference::System, Some("en-US"), AppLocale::ZhCn),
        AppLocale::EnUs
    );
    assert_eq!(
        resolve_locale(LanguagePreference::System, Some("de-DE"), AppLocale::ZhCn),
        AppLocale::ZhCn
    );
    assert_eq!(
        resolve_locale(LanguagePreference::ZhCn, Some("en-US"), AppLocale::EnUs),
        AppLocale::ZhCn
    );

    let mut params = BTreeMap::new();
    params.insert("name", MessageArg::from("夜航星"));
    assert_eq!(
        format_message("正在 播放 {name} 吗", &params),
        "正在播放夜航星吗"
    );
    assert_eq!(
        format_message("Now playing {name}", &params),
        "Now playing 夜航星"
    );

    assert!(!translate(AppLocale::EnUs, "common.play").is_empty());
    assert_eq!(
        translate_or_default(AppLocale::ZhCn, "__missing.key__", &params, "fallback"),
        "fallback"
    );
    assert_eq!(
        translate_with(AppLocale::ZhCn, "missing.{name}", &params),
        "missing.夜航星"
    );
}

#[test]
fn editing_current_lyrics_preserves_imported_named_profiles() {
    let dir=TempDir::new().unwrap();let file=dir.path().join("settings.json");
    let preset=serde_json::json!({"schemaVersion":1,"activeId":"custom-reading","custom":[{"id":"custom-reading","name":"阅读","appearance":{"focusLineCount":3}}]});
    std::fs::write(&file,serde_json::to_vec(&serde_json::json!({"lyricsPresets":preset})).unwrap()).unwrap();
    let store=SettingsStore::load_or_default(&file,&dir.path().join("cache")).unwrap();
    store.update(|s|s.lyrics_appearance=Some(serde_json::json!({"fontSize":20}))).unwrap();
    let disk:serde_json::Value=serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(disk["lyricsPresets"],preset);assert_eq!(disk["lyricsAppearance"]["fontSize"],20);
}

#[test]
fn settings_store_normalization_atomic_save_and_backup_recovery() {
    let dir = TempDir::new().unwrap();
    let settings_path = dir.path().join("settings.json");
    let default_cache = dir.path().join("cache");

    let store = SettingsStore::load_or_default(&settings_path, &default_cache).unwrap();
    let updated = store
        .update(|s| {
            s.launch_at_login = true;
            s.close_window_behavior = twilight_core::CloseWindowBehavior::Tray;
            s.audio_device_profiles.volume_ceiling = 0.6;
            s.software_volume = 0.95; // clamped to volume_ceiling
            s.now_playing_fluid.speed = 9.9; // clamped to 2.5
            s.window_transparency_effect.surface_opacity = 5; // clamped to 20
            s.window_transparency_effect.surface_blur = 120; // clamped to 60
            s.sleep_timer.default_minutes = 0; // clamped to 1
            s.sleep_timer.fade_seconds = 999; // clamped to 120
            s.library_folders = vec![
                r"D:\Music\Lossless\".to_string(),
                r"d:/music/lossless".to_string(),
            ];
            s.library_exclusions = vec![r"D:\Music\Lossless\Temp\".to_string()];
            s.track_activation_mode = TrackActivationMode::DoubleClick;
            s.theme = ThemeMode::Dark;
        })
        .unwrap();

    assert!(updated.auto_launch);
    assert!(updated.close_to_tray);
    assert_eq!(updated.cache_path, default_cache.to_string_lossy());
    assert_eq!(updated.music_cache_path, updated.cache_path);
    assert!((updated.software_volume - 0.6).abs() < 1e-9);
    assert!((updated.now_playing_fluid.speed - 2.5).abs() < 1e-9);
    assert_eq!(updated.window_transparency_effect.surface_opacity, 20);
    assert_eq!(updated.window_transparency_effect.surface_blur, 60);
    assert_eq!(updated.sleep_timer.default_minutes, 1);
    assert_eq!(updated.sleep_timer.fade_seconds, 120);
    assert_eq!(updated.library_folders.len(), 1);
    assert_eq!(updated.library_exclusions.len(), 1);
    assert_eq!(
        MotionPreference::System.resolve(true),
        MotionPreference::Reduced
    );
    assert_eq!(
        MotionPreference::System.resolve(false),
        MotionPreference::Full
    );

    // Save twice so `.bak` exists, then corrupt primary `settings.json` and confirm `.bak` recovery
    let mut second = updated.clone();
    second.software_volume = 0.45;
    store.update(|s| *s = second).unwrap();
    fs::write(&settings_path, "{corrupt json!!!").unwrap();

    let recovered = SettingsStore::load_or_default(&settings_path, &default_cache).unwrap();
    assert!((recovered.snapshot().software_volume - 0.6).abs() < 1e-9);
}

#[test]
fn scanner_cue_sacd_incremental_reconcile_and_watcher_burst() {
    let dir = TempDir::new().unwrap();
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let root = dir.path().join("music");
    let excluded_dir = root.join("excluded");
    fs::create_dir_all(&excluded_dir).unwrap();

    let wav_path = root.join("Album").join("DiscImage.wav");
    let solo_wav = root.join("Solo.wav");
    let excluded_wav = excluded_dir.join("IgnoreMe.wav");
    let fake_iso = root.join("Master.iso");
    write_test_wav(&wav_path, 4.0);
    write_test_wav(&solo_wav, 2.0);
    write_test_wav(&excluded_wav, 1.0);
    fs::write(&fake_iso, b"SACD_STUB_ISO").unwrap();

    let cue_path = root.join("Album").join("DiscImage.cue");
    fs::write(
        &cue_path,
        "PERFORMER \"Twilight Band\"\r\nTITLE \"Echo Suite\"\r\nFILE \"DiscImage.wav\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"Prelude\"\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    TITLE \"Finale\"\r\n    INDEX 01 00:02:00\r\n",
    )
    .unwrap();

    // Seed exclusion rule in SQLite
    let excl_norm =
        twilight_db::identity::normalize_portable_library_path(&excluded_dir.to_string_lossy());
    db.write(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO library_exclusions(path, created_at) VALUES (?1, 1000)",
            params![excl_norm],
        )?;
        Ok(())
    })
    .unwrap();

    let scanner = LibraryScanner::new(db.clone()).with_sacd_probe(Arc::new(MockSacdProbe));
    let cover_dir = dir.path().join("covers");
    let pass1 = scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            cover_cache_dir: Some(cover_dir.clone()),
            reconcile_removals: true,
            legacy_userdata_dir: None,
        })
        .unwrap();

    assert!(pass1.errors.is_empty(), "errors: {:?}", pass1.errors);
    assert_eq!(pass1.cue_sheets_parsed, 1);
    assert!(pass1.tracks_upserted >= 4); // 2 CUE + 1 Solo + 1 SACD ISO track

    // Verify Paged reader shows CUE + SACD ISO tracks while excluded file is absent
    let snap = query_window_snapshot(
        &db,
        &LibraryQuery {
            sort: LibrarySort::Title,
            ..Default::default()
        },
    )
    .unwrap();
    let page = LibraryPagedReader::new(8)
        .hydrate_window(&db, &snap, 0, 50)
        .unwrap();
    let titles: Vec<&str> = page.items.iter().map(|t| t.title.as_str()).collect();
    assert!(titles.contains(&"Prelude"));
    assert!(titles.contains(&"Finale"));
    assert!(titles.contains(&"DSD Nocturne"));
    assert!(!titles.contains(&"IgnoreMe"));

    // Pass 2: incremental scan should skip unchanged files
    let pass2 = scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            cover_cache_dir: Some(cover_dir.clone()),
            reconcile_removals: true,
            legacy_userdata_dir: None,
        })
        .unwrap();
    assert!(pass2.skipped_unchanged >= 2);
    assert_eq!(pass2.tracks_removed, 0);

    // Delete `Solo.wav` and confirm pass 3 reconciles removal + writes `library_history`
    fs::remove_file(&solo_wav).unwrap();
    let pass3 = scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            cover_cache_dir: Some(cover_dir),
            reconcile_removals: true,
            legacy_userdata_dir: None,
        })
        .unwrap();
    assert!(pass3.tracks_removed >= 1);

    // Test LibraryWatcherService exclusion, path suppression & >256 burst collapse
    let watcher = LibraryWatcherService::start(Duration::from_millis(80), None).unwrap();
    watcher.apply_roots(std::slice::from_ref(&root)).unwrap();
    watcher.set_exclusions(vec![excluded_dir.to_string_lossy().into_owned()]);

    let suppressed_file = root.join("Suppressed.flac");
    watcher.suppress_path(&suppressed_file);
    watcher.push_synthetic_event(Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![suppressed_file.clone()],
        attrs: Default::default(),
    });
    watcher.push_synthetic_event(Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![excluded_dir.join("Blocked.flac")],
        attrs: Default::default(),
    });
    let normal_file = root.join("Fresh.flac");
    watcher.push_synthetic_event(Event {
        kind: EventKind::Modify(ModifyKind::Any),
        paths: vec![normal_file.clone()],
        attrs: Default::default(),
    });
    std::thread::sleep(Duration::from_millis(220));
    let settled = watcher.drain_settled_changes();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].path, normal_file);
    assert_eq!(settled[0].kind, WatchChangeKind::Upsert);

    // Trigger burst overflow > MAX_BATCHED_WATCH_EVENTS_PER_ROOT
    for i in 0..=(MAX_BATCHED_WATCH_EVENTS_PER_ROOT + 10) {
        watcher.push_synthetic_event(Event {
            kind: EventKind::Remove(RemoveKind::File),
            paths: vec![root.join(format!("track_{i}.flac"))],
            attrs: Default::default(),
        });
    }
    std::thread::sleep(Duration::from_millis(220));
    let burst = watcher.drain_settled_changes();
    assert_eq!(burst.len(), 1);
    assert_eq!(burst[0].kind, WatchChangeKind::Reconcile);

    watcher.push_synthetic_event(Event::new(EventKind::Other).set_flag(Flag::Rescan));
    std::thread::sleep(Duration::from_millis(220));
    let overflow = watcher.drain_settled_changes();
    assert_eq!(overflow.len(), 1);
    assert_eq!(overflow[0].root, root);
    assert_eq!(overflow[0].path, root);
    assert_eq!(overflow[0].kind, WatchChangeKind::Reconcile);

    watcher.push_synthetic_event(
        Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(root.join("dotted.folder")),
    );
    std::thread::sleep(Duration::from_millis(220));
    let folder = watcher.drain_settled_changes();
    assert_eq!(folder.len(), 1);
    assert_eq!(folder[0].kind, WatchChangeKind::Reconcile);
}

#[test]
fn playback_clock_sleep_timer_coordinator_and_live_tae_integration() {
    // 1. PlaybackSessionClock
    let mut clock = twilight_core::PlaybackSessionClock::new(1_000);
    let snap = clock.begin(
        PlaybackClockTransition {
            track_id: "tr_1".to_string(),
            position: 10.0,
            duration: Some(200.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
        },
        1_000,
    );
    assert_eq!(snap.epoch, 1);

    // Reject stale epoch
    let stale = clock.ingest(PlaybackClockSample {
        track_id: "tr_1".to_string(),
        epoch: 0,
        position: 11.0,
        duration: Some(200.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: 1_500,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    assert!(!stale.accepted);
    assert_eq!(stale.reason, Some(PlaybackClockRejectReason::StaleEpoch));

    // Reject transition guard mismatch (> confirmation tolerance right after begin)
    let mismatch = clock.ingest(PlaybackClockSample {
        track_id: "tr_1".to_string(),
        epoch: 1,
        position: 85.0,
        duration: Some(200.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: 1_200,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    assert!(!mismatch.accepted);
    assert_eq!(
        mismatch.reason,
        Some(PlaybackClockRejectReason::TransitionMismatch)
    );

    // Valid sample advances cleanly
    let valid = clock.ingest(PlaybackClockSample {
        track_id: "tr_1".to_string(),
        epoch: 1,
        position: 10.4,
        duration: Some(200.0),
        rate: Some(1.0),
        state: Some(PlaybackTransportState::Playing),
        sampled_at_ms: 1_400,
        source: PlaybackSampleSource::NativeTimePos,
        expected_rewind: false,
    });
    assert!(valid.accepted);
    assert!(valid.advanced);
    assert!(clock.position_at(1_900) > 10.8);

    // Stall detection past max_prediction_gap_ms
    let stalled = clock.estimate(20_000).unwrap();
    assert!(stalled.needs_resync);
    assert_eq!(stalled.state, PlaybackTransportState::Stalled);

    // 2. SleepTimerController (fade + TrackEnd + QueueEnd)
    let mut timer = SleepTimerController::new();
    timer.configure(
        SleepTimerMode::Minutes,
        1,
        SleepTimerSettings {
            default_minutes: 1,
            fade_seconds: 10,
        },
        false,
        10_000,
    );
    assert_eq!(timer.tick(30_000, true), SleepTimerAction::None);
    assert_eq!(timer.tick(70_000, true), SleepTimerAction::FadeGain(1.0));
    match timer.tick(75_000, true) {
        SleepTimerAction::FadeGain(g) => assert!((g - 0.5).abs() < 0.05),
        other => panic!("expected linear half fade gain, got {other:?}"),
    }
    assert_eq!(timer.tick(80_000, true), SleepTimerAction::PauseNow);

    timer.configure(
        SleepTimerMode::TrackEnd,
        1,
        SleepTimerSettings::default(),
        true,
        0,
    );
    assert_eq!(
        timer.on_boundary(false, 1_000),
        SleepTimerAction::FadeGain(1.0)
    );

    timer.configure(
        SleepTimerMode::QueueEnd,
        1,
        SleepTimerSettings {
            default_minutes: 1,
            fade_seconds: 0,
        },
        false,
        0,
    );
    assert_eq!(timer.on_boundary(false, 1_000), SleepTimerAction::None);
    assert_eq!(timer.on_boundary(true, 2_000), SleepTimerAction::PauseNow);

    // 3. PlaybackCoordinator + SQLite Queue + Live NativeAudioStack (`tae::Engine`)
    let dir = TempDir::new().unwrap();
    let db = TwilightDb::open(dir.path().join("pb.sqlite")).unwrap();
    let wav1 = dir.path().join("a.wav");
    let wav2 = dir.path().join("b.wav");
    write_test_wav(&wav1, 12.5);
    write_test_wav(&wav2, 12.5);
    let scanner = LibraryScanner::new(db.clone());
    scanner
        .scan(&ScanOptions {
            roots: vec![dir.path().to_path_buf()],
            ..Default::default()
        })
        .unwrap();
    let snap = query_window_snapshot(&db, &LibraryQuery::default()).unwrap();
    let page = LibraryPagedReader::new(8)
        .hydrate_window(&db, &snap, 0, 10)
        .unwrap();
    assert_eq!(page.items.len(), 2);

    let engine = Arc::new(Engine::new().expect("tae Engine initializes against DLL"));
    let native = NativeAudioStack::from_engine(Arc::clone(&engine));
    let mut settings = AppSettings::default();
    settings.previous_button_action = PreviousButtonAction::Restart;
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("playback-session.json"),
        dir.path().join("queue-workspace.json"),
    );
    let coord = PlaybackCoordinator::new(db.clone(), Some(native), persistence, &settings).unwrap();
    let queue_items: Vec<QueueInsertItem> = page
        .items
        .iter()
        .map(|t| QueueInsertItem {
            track_id: t.id.clone(),
            snapshot_json: None,
        })
        .collect();
    let loaded = coord
        .load_tracks(
            &queue_items,
            1,
            PlaybackOrderMode::Sequential,
            "library",
            false,
        )
        .unwrap();
    assert_eq!(loaded.window.as_ref().unwrap().queue.index, 1);

    // Seek past 3s -> Previous resets to 0.0 instead of changing track
    coord.seek(4.5).unwrap();
    let restarted = coord.previous(false).unwrap();
    assert_eq!(restarted.window.as_ref().unwrap().queue.index, 1);
    assert!((restarted.clock.position - 0.0).abs() < 1e-6);

    // Live DSP graph + Audition + VisualizationLease
    let processing = AudioProcessingSettings::default();
    let mut dsp_cfg = DspGraphConfig {
        enabled: true,
        ..Default::default()
    };
    let mut eq_params = serde_json::Map::new();
    eq_params.insert("preampDb".to_string(), serde_json::json!(1.0));
    dsp_cfg.nodes.push(DspNode {
        extra: Default::default(),
        id: "eq-main".to_string(),
        node_type: DspNodeType::Equalizer,
        enabled: true,
        bypassed: false,
        params: eq_params,
        label: Some("Main EQ".to_string()),
    });
    let _status = coord
        .apply_dsp_state(processing.clone(), dsp_cfg.clone(), true)
        .unwrap();
    let audition = coord
        .start_dsp_audition(&wav1.to_string_lossy(), 0.0, 11.0, processing, dsp_cfg, 50)
        .unwrap();
    assert!(audition.active);
    let switched = coord.select_audition_branch(AuditionBranch::B).unwrap();
    assert_eq!(switched.branch, AuditionBranch::B);
    let ended = coord.end_dsp_audition(true).unwrap();
    assert!(!ended.active);

    let _lease = coord.acquire_visualization_lease().unwrap();
    let _vis = coord
        .sample_visualization(&VisualizationOptions::default())
        .unwrap();
    assert!(coord.native_playback_info().unwrap().is_some());

    // Save + restore session + workspace session cap
    coord.seek(2.25).unwrap();
    coord
        .save_playback_session(PlaybackResumeMode::TrackAndPosition)
        .unwrap();
    coord
        .save_named_queue_session("Late Night Session")
        .unwrap();
    assert_eq!(coord.named_queue_sessions().len(), 1);
    let restored = coord
        .restore_playback_session(PlaybackResumeMode::TrackAndPosition)
        .unwrap()
        .unwrap();
    assert!((restored.clock.position - 2.25).abs() < 1e-6);
}

#[test]
fn m1_verifier_regression_fixes_for_cue_replaygain_sacd_sleeptimer_and_partial_settings() {
    let dir = TempDir::new().unwrap();
    let db = TwilightDb::open(dir.path().join("reg.sqlite")).unwrap();

    let wav_cue = dir.path().join("disc.wav");
    let wav_second = dir.path().join("second.wav");
    write_test_wav(&wav_cue, 4.0);
    write_test_wav(&wav_second, 4.0);

    // 1. Seed a CUE track with ReplayGain + an SACD ISO track with multi-channel isoTracks URI
    let rg_json = serde_json::json!({
        "replayGainTrackGainDb": -4.25,
        "replayGainAlbumGainDb": -5.1,
        "replayGainTrackPeak": 0.91,
        "replayGainAlbumPeak": 0.95,
        "r128TrackGainDb": -3.5
    })
    .to_string();

    twilight_db::library::upsert_physical_files(
        &db,
        &[twilight_db::library::PhysicalFileInput {
            file_key: "fk_disc".to_string(),
            abs_path: wav_cue.to_string_lossy().into_owned(),
            size: 1024,
            mtime_ms: 100,
            ..Default::default()
        }],
    )
    .unwrap();

    twilight_db::library::upsert_tracks(
        &db,
        &[
            twilight_db::library::TrackInput {
                id: "cue_open_end".to_string(),
                file_key: "fk_disc".to_string(),
                source: "local".to_string(),
                title: "CUE Segment".to_string(),
                artist: "Artist".to_string(),
                album: "Disc".to_string(),
                duration: 2.0,
                cue_start_sec: Some(1.0),
                cue_end_sec: None,
                file_path: wav_cue.to_string_lossy().into_owned(),
                replaygain_json: Some(rg_json),
                ..Default::default()
            },
            twilight_db::library::TrackInput {
                id: "normal_2".to_string(),
                file_key: "fk_disc".to_string(),
                source: "local".to_string(),
                title: "Second Track".to_string(),
                artist: "Artist".to_string(),
                album: "Disc".to_string(),
                duration: 4.0,
                file_path: wav_second.to_string_lossy().into_owned(),
                ..Default::default()
            },
            twilight_db::library::TrackInput {
                id: "sacd_mch_2".to_string(),
                file_key: "fk_disc".to_string(),
                source: "local".to_string(),
                title: "SACD Multi".to_string(),
                artist: "Ensemble".to_string(),
                album: "Hybrid Disc".to_string(),
                duration: 200.0,
                sacd_iso_track: Some(2),
                file_path: "D:/Audio/Hybrid.iso".to_string(),
                source_payload_json: Some(
                    serde_json::json!({
                        "sacdSource": "D:/Audio/Hybrid.iso?area=mch&track=2",
                        "subTrack": "mch:2"
                    })
                    .to_string(),
                ),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let engine = Arc::new(Engine::new().expect("tae Engine initializes"));
    let native = NativeAudioStack::from_engine(Arc::clone(&engine));
    let settings = AppSettings::default();
    let persistence = PlaybackWorkspacePersistence::new(
        dir.path().join("pb-session.json"),
        dir.path().join("q-workspace.json"),
    );
    let coord = PlaybackCoordinator::new(db.clone(), Some(native), persistence, &settings).unwrap();

    // Load [cue_open_end, normal_2] -> sync_native_window must fall back to load_queue when rebind returns false
    let items = vec![
        QueueInsertItem {
            track_id: "cue_open_end".to_string(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "normal_2".to_string(),
            snapshot_json: None,
        },
    ];
    let st = coord
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "library", false)
        .unwrap();
    let cur_view = st.window.as_ref().unwrap().current.as_ref().unwrap();
    let q_cue = build_tae_queue_item(&db, cur_view);
    assert!(q_cue.cue_range.is_none());
    assert_eq!(q_cue.cue_start_seconds, Some(1.0));
    assert_eq!(q_cue.cue_end_seconds, Some(3.0));
    assert_eq!(q_cue.replay_gain_track_db, Some(-4.25));
    assert_eq!(q_cue.replay_gain_album_db, Some(-5.1));
    assert_eq!(q_cue.replay_gain_track_peak, Some(0.91));
    assert_eq!(q_cue.replay_gain_album_peak, Some(0.95));
    assert_eq!(
        q_cue.replay_gain.as_ref().and_then(|g| g.track_gain_db),
        Some(-4.25)
    );

    // Live DLL queue state confirms CUE queue was accepted cleanly (not rejected!) and populated 2 items
    let engine_q = engine.queue_state().unwrap();
    assert_eq!(engine_q.size, 2);

    // Verify SleepTimer TrackEnd PauseNow advances SQLite + syncs clock & native engine cleanly paused at track 1 (0.0s)
    coord.play().unwrap();
    coord.configure_sleep_timer(
        SleepTimerMode::TrackEnd,
        1,
        SleepTimerSettings {
            default_minutes: 1,
            fade_seconds: 0,
        },
        true,
    );
    let (after_boundary, stopped) = coord.on_track_ended().unwrap();
    assert!(stopped);
    assert_eq!(after_boundary.clock.track_id, "normal_2");
    assert_eq!(after_boundary.clock.state, PlaybackTransportState::Paused);
    assert!((after_boundary.clock.position - 0.0).abs() < 1e-6);

    // Verify multi-track SACD `isoTracks` JSON expansion & QueueItem.source URI hydration
    let sacd_json = serde_json::json!({
        "container": "SACD ISO",
        "playable": false,
        "isoTracks": [
            {
                "source": "D:/Audio/Hybrid.iso?area=2ch&track=1",
                "title": "Stereo Opening",
                "artist": "Ensemble",
                "album": "Hybrid Disc",
                "trackNumber": "1",
                "duration": 120.5,
                "sampleRate": 2822400,
                "bitDepth": 1,
                "codec": "dsd",
                "playable": true
            },
            {
                "source": "D:/Audio/Hybrid.iso?area=mch&track=2",
                "title": "Unplayable DST",
                "trackNumber": "2",
                "duration": 180.0,
                "codec": "dst",
                "playable": false
            }
        ]
    })
    .to_string();
    let parsed_iso = parse_sacd_iso_metadata_json(Path::new("D:/Audio/Hybrid.iso"), &sacd_json);
    assert_eq!(parsed_iso.len(), 1);
    assert_eq!(
        parsed_iso[0].source_uri.as_deref(),
        Some("D:/Audio/Hybrid.iso?area=2ch&track=1")
    );

    let coord_offline = PlaybackCoordinator::new(
        db.clone(),
        None,
        PlaybackWorkspacePersistence::new(
            dir.path().join("pb-offline.json"),
            dir.path().join("q-offline.json"),
        ),
        &settings,
    )
    .unwrap();
    let sacd_win = coord_offline
        .load_tracks(
            &[QueueInsertItem {
                track_id: "sacd_mch_2".to_string(),
                snapshot_json: None,
            }],
            0,
            PlaybackOrderMode::Sequential,
            "library",
            false,
        )
        .unwrap();
    let q_sacd = build_tae_queue_item(
        &db,
        sacd_win.window.as_ref().unwrap().current.as_ref().unwrap(),
    );
    assert_eq!(q_sacd.source, "D:/Audio/Hybrid.iso?area=mch&track=2");
    assert!(q_sacd.sub_track.is_none());

    // Verify partial nested legacy settings JSON deserializes cleanly with defaults for omitted siblings
    let store = SettingsStore::load_or_default(
        dir.path().join("partial-settings.json"),
        dir.path().join("cache"),
    )
    .unwrap();
    let imported = store
        .import_legacy_json(
            r#"{
                "language": "en-US",
                "sleepTimer": { "defaultMinutes": 45 },
                "nowPlayingFluid": { "speed": 1.5 },
                "windowTransparencyEffect": { "surfaceBlur": 12 },
                "cachePolicy": { "cover": false },
                "globalShortcutBindings": { "playPause": "Ctrl+Space" },
                "audioDeviceProfiles": { "volumeCeiling": 0.85 }
            }"#,
        )
        .unwrap();
    assert_eq!(imported.sleep_timer.default_minutes, 45);
    assert_eq!(imported.sleep_timer.fade_seconds, 10);
    assert!((imported.now_playing_fluid.speed - 1.5).abs() < 1e-6);
    assert!(imported.now_playing_fluid.audio_reactive);
    assert_eq!(imported.window_transparency_effect.surface_blur, 12);
    assert_eq!(imported.window_transparency_effect.surface_opacity, 55);
    assert!(!imported.cache_policy.cover);
    assert!(imported.cache_policy.lyrics);
    assert_eq!(imported.global_shortcut_bindings.play_pause, "Ctrl+Space");
    assert!((imported.audio_device_profiles.volume_ceiling - 0.85).abs() < 1e-6);
}

#[test]
fn navigation_command_palette_lyrics_and_listening_stats() {
    // 1. 18 Canonical Navigation Targets, Sidebar grouping & History dedupe
    let pages = builtin_navigation_pages();
    assert_eq!(pages.len(), 16);
    assert_eq!(all_canonical_navigation_targets().len(), 18);

    let prefs = NavigationPagePreferences {
        version: 1,
        order: Vec::new(),
        hidden: Vec::new(),
    };
    let visible: Vec<_> = pages
        .iter()
        .filter(|p| is_navigation_page_visible(p, &prefs))
        .cloned()
        .collect();
    assert_eq!(visible.len(), 13);
    let sidebar = build_sidebar_entries(&visible);
    let top_ids: Vec<&str> = sidebar.iter().map(|e| e.id()).collect();
    assert_eq!(
        top_ids,
        vec![
            "local-home",
            "search",
            "streaming",
            "local-library",
            "recent"
        ]
    );
    assert_eq!(sidebar_group_id("recent"), None);

    let draft = move_navigation_page(
        &create_navigation_page_draft(&pages, &prefs),
        "albums",
        "local-home",
    );
    let ordered = order_navigation_pages(&pages, &draft);
    assert_eq!(ordered[0].id, "albums");

    let mut nav = NavigationController::new();
    nav.navigate(
        NavigationPageTarget::Local {
            category: "albums".to_string(),
            filter: Some("album:1".to_string()),
        },
        false,
    );
    nav.open_overlay(NavigationOverlay::Theme);
    assert_eq!(nav.overlay(), Some(NavigationOverlay::Appearance));
    assert!(nav.dispatch_history_command(HistoryDirection::Back, 1_000));
    assert_eq!(nav.overlay(), None);
    // Within 80ms duplicate suppression fires
    assert!(!nav.dispatch_history_command(HistoryDirection::Back, 1_040));
    // Beyond 80ms goes back to local-home
    assert!(nav.dispatch_history_command(HistoryDirection::Back, 1_120));
    assert_eq!(nav.page_target().target_id(), "local-home");
    assert!(nav.go_forward());

    let mut back_stack = BackStack::default();
    let tok = back_stack.push(Some("返回详情".to_string()));
    assert_eq!(back_stack.top_hint(), Some("返回详情"));
    assert!(back_stack.remove(tok));
    assert!(!back_stack.can_go_back());

    // Direct HistoryCommandRouter XBUTTON mapping & 80ms dedupe
    let mut router = HistoryCommandRouter::default();
    assert!(!router.handle_mouse_button(0, 100, |_| true));
    assert!(router.handle_mouse_button(3, 100, |d| d == HistoryDirection::Back));
    assert!(!router.handle_mouse_button(3, 130, |_| true));
    assert!(router.handle_mouse_button(4, 140, |d| d == HistoryDirection::Forward));
    assert_eq!(
        NavigationPageTarget::Recent {
            scope: RecentScope::All
        }
        .target_id(),
        "recent"
    );

    // Restore legacy theme-workshop session cleanly
    let saved = NavigationSessionDocument {
        version: 1,
        page_target: NavigationPageTarget::Plugin {
            page: twilight_core::PluginPageContribution {
                plugin_id: "com.twilightecho.tool.theme-workshop".to_string(),
                id: "theme-workshop".to_string(),
                title: "Workshop".to_string(),
                description: String::new(),
                command: "open".to_string(),
                unavailable_reason: None,
            },
        },
        history: vec![NavigationPageTarget::Streaming {
            tab: StreamingPageTab::Discover,
        }],
        last_local: NavigationPageTarget::local_home(),
        overlay: None,
        overlay_history: Vec::new(),
        menu_open: false,
        settings_section: twilight_core::SettingsSection::Overview,
        theme_studio_domain: twilight_core::ThemeStudioDomain::Presets,
        appearance_tab: twilight_core::AppearanceWorkspaceTab::Adjust,
        login_profile_mode: false,
        login_provider_id: None,
    };
    nav.restore_session(saved);
    assert_eq!(nav.overlay(), Some(NavigationOverlay::Appearance));
    assert_eq!(
        nav.appearance_tab(),
        twilight_core::AppearanceWorkspaceTab::Workshop
    );
    assert_eq!(nav.page_target().target_id(), "discover");

    // 2. Command Palette Pinyin Initials & `>` filter
    let actions = CommandPaletteRegistry::build_actions(
        &CommandPaletteContext {
            has_current_track: true,
            current_track_title: Some("夜航星".to_string()),
            playing: true,
            lyrics_visible: true,
            queue_len: 3,
            ..Default::default()
        },
        &build_navigation_pages(&[]),
    );
    assert!(
        filter_command_palette_actions(&actions, "")
            .iter()
            .all(|a| a.group == CommandPaletteGroup::Operation)
    );
    assert!(
        filter_command_palette_actions(&actions, "jhq")
            .iter()
            .any(|a| a.id == "equalizer")
    );
    assert!(
        filter_command_palette_actions(&actions, ">yhms")
            .iter()
            .any(|a| a.id == "afterglow")
    );
    assert!(
        filter_command_palette_actions(&actions, "zmgc")
            .iter()
            .any(|a| a.id == "hide-lyrics")
    );
    assert!(
        filter_command_palette_actions(&actions, "mnbfq")
            .iter()
            .any(|a| a.id == "mini-player")
    );
    assert!(
        filter_command_palette_actions(&actions, "kjj")
            .iter()
            .any(|a| a.id == "shortcut-cheat-sheet")
    );
    assert!(
        filter_command_palette_actions(&actions, "扫描")
            .iter()
            .any(|a| a.group == CommandPaletteGroup::Settings)
    );

    // 2b. English navigation pages, sidebar group names, and Command Palette localization
    let en_pages = builtin_navigation_pages_for(AppLocale::EnUs);
    assert_eq!(en_pages.len(), 16);
    assert_eq!(en_pages[0].title, "Home");
    assert_eq!(SidebarGroupId::Streaming.label(AppLocale::EnUs), "Streaming");
    assert_eq!(
        SidebarGroupId::LocalLibrary.label(AppLocale::EnUs),
        "Music Library"
    );
    let en_actions = CommandPaletteRegistry::build_actions(
        &CommandPaletteContext {
            has_current_track: false,
            playing: false,
            lyrics_visible: false,
            queue_len: 0,
            can_undo_queue: false,
            translator: Some(Translator::new(AppLocale::EnUs)),
            ..Default::default()
        },
        &build_navigation_pages_for(AppLocale::EnUs, &[]),
    );
    let has_cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    for action in &en_actions {
        assert!(
            !has_cjk(&action.title),
            "unexpected CJK in en-US action title {}: {:?}",
            action.id,
            action.title
        );
        assert!(
            !has_cjk(&action.description),
            "unexpected CJK in en-US action description {}: {:?}",
            action.id,
            action.description
        );
        if let Some(reason) = &action.disabled_reason {
            assert!(
                !has_cjk(reason),
                "unexpected CJK in en-US disabled_reason {}: {:?}",
                action.id,
                reason
            );
        }
    }
    assert!(
        filter_command_palette_actions(&en_actions, "Equalizer")
            .iter()
            .any(|a| a.id == "equalizer")
    );
    assert!(
        filter_command_palette_actions(&en_actions, "Settings")
            .iter()
            .any(|a| a.id == "settings")
    );

    // 3. LyricsSessionController & ListeningStatsService
    let dir = TempDir::new().unwrap();
    let db = TwilightDb::open(dir.path().join("analytics.sqlite")).unwrap();
    let lyrics_ctrl =
        LyricsSessionController::load_or_default(db.clone(), dir.path().join("lyrics.json"))
            .unwrap();
    let lrc_file = dir.path().join("song.lrc");
    lyrics_ctrl
        .save_sidecar_lrc(
            "track_1",
            &lrc_file,
            "[00:01.00]<00:01.00>Echo <00:02.00>Night\n[00:05.00]Second Line\n",
        )
        .unwrap();
    lyrics_ctrl.set_global_offset_ms(500).unwrap();
    lyrics_ctrl
        .set_track_override(
            "track_1",
            LyricTrackOverride {
                offset_ms: 500,
                source: LyricSourcePreference::Auto,
                original_selection: Some(LyricLayerSourceSelection::Manual),
                translation_selection: None,
                romanization_selection: None,
                original: Some(
                    "[00:01.00]<00:01.00>Echo <00:02.00>Night\n[00:05.00]Second Line\n".to_string(),
                ),
                translation: Some("[00:01.00]回响之夜\n[00:05.00]第二行\n".to_string()),
                romanization: None,
                updated_at: String::new(),
            },
        )
        .unwrap();

    let resolved = lyrics_ctrl.resolve_track_lyrics(&TrackLyricsRequest {
        track_id: "track_1".to_string(),
        ..Default::default()
    });
    assert_eq!(resolved.original_source, Some(LyricSource::Manual));
    assert!((resolved.effective_offset_seconds - 1.0).abs() < 1e-6);
    assert_eq!(resolved.lines.len(), 2);
    let frame = LyricsSessionController::compute_sync_frame(&resolved, 1.5); // eff = 2.5 -> 2nd word
    assert_eq!(frame.active_line_index, Some(0));
    assert_eq!(frame.active_word_index, Some(1));

    // ListeningStatsService
    assert!(is_listening_stats_day("2024-02-29"));
    assert!(!is_listening_stats_day("2025-02-29"));
    assert_eq!(utc_day_key_from_epoch_ms(0), "1970-01-01");

    let stats = ListeningStatsService::new(db);
    stats
        .record_event(&ListeningEventInput {
            stat_key: "t1".to_string(),
            title: "Starlight".to_string(),
            artist: "Composer A".to_string(),
            day_key: Some("2026-11-17".to_string()),
            delta_seconds: 120.0,
            delta_plays: 1,
            delta_skips: 0,
            delta_completions: 1,
            played_at_ms: Some(10_000),
            cover: None,
            cover_source: None,
        })
        .unwrap();
    stats
        .record_event(&ListeningEventInput {
            stat_key: "t2".to_string(),
            title: "Dawn".to_string(),
            artist: "Composer A".to_string(),
            day_key: Some("2026-11-18".to_string()),
            delta_seconds: 240.0,
            delta_plays: 2,
            delta_skips: 1,
            delta_completions: 1,
            played_at_ms: Some(20_000),
            cover: None,
            cover_source: None,
        })
        .unwrap();

    assert_eq!(stats.top_tracks(10).unwrap()[0].stat_key, "t2");
    assert_eq!(stats.top_artists(10).unwrap()[0].track_count, 2);
    let summary = stats.analytics_summary("2026-11-18", 7).unwrap();
    assert!((summary.total_seconds - 360.0).abs() < 1e-6);
    assert_eq!(summary.longest_streak, 2);
    assert_eq!(summary.trend_direction, PeriodTrendDirection::New);

    stats
        .clear_range(Some("2026-11-17"), Some("2026-11-17"))
        .unwrap();
    assert_eq!(stats.recent_tracks(10).unwrap().len(), 1);
}

#[test]
fn app_core_bootstrap_legacy_sync_and_runtime_info() {
    let runtime = CoreRuntimeInfo::default();
    assert!(!runtime.app_version.is_empty());
    assert!(!runtime.audio_engine_version.is_empty());

    let sandbox = TempDir::new().unwrap();
    let legacy_dir = sandbox.path().join("legacy_TwilightEcho");
    fs::create_dir_all(&legacy_dir).unwrap();

    // Synthesize Electron `%APPDATA%\TwilightEcho\music-library.sqlite` + `settings.json`
    let legacy_db = Connection::open_with_flags(
        legacy_dir.join("music-library.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )
    .unwrap();
    legacy_db
        .execute_batch(
            r#"
            CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE files(file_key TEXT PRIMARY KEY, file_path TEXT NOT NULL, audio_metadata TEXT);
            CREATE TABLE tracks(seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, file_key TEXT NOT NULL, version INTEGER NOT NULL DEFAULT 1, payload TEXT NOT NULL);
            CREATE TABLE personal_preference_values(profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, target_key));

            INSERT INTO meta VALUES('library_revision', '1');
            INSERT INTO files(file_key, file_path, audio_metadata) VALUES('fk_leg', 'D:/Music/legacy.flac', '{"size":12345,"mtimeMs":1700000000000}');
            INSERT INTO tracks(id, file_key, version, payload) VALUES (
                'leg_1',
                'fk_leg',
                1,
                '{"title":"Legacy Anthem","artist":"Old Artist","album":"Archive Album","duration":198.5,"filePath":"D:/Music/legacy.flac","source":"local","isFavorite":true,"ratingSteps":8}'
            );
            INSERT INTO personal_preference_values(profile_id, target_key, kind, state, revision, updated_at)
            VALUES ('default', '["entity","track","leg_1"]', 'track', 'favorite', 1, 1700000000000);
            "#,
        )
        .unwrap();
    drop(legacy_db);

    fs::write(
        legacy_dir.join("settings.json"),
        r#"{"language":"en-US","softwareVolume":0.55}"#,
    )
    .unwrap();

    let paths = AppCorePaths::isolated(sandbox.path().join("gpui_app"))
        .with_legacy_userdata_dir(&legacy_dir);
    let core = AppCore::bootstrap(paths, None, true).unwrap();

    assert!(
        core.last_legacy_sync_error().is_none(),
        "{:?}",
        core.last_legacy_sync_error()
    );
    assert_eq!(core.resolved_locale(), AppLocale::EnUs);
    assert!((core.settings().snapshot().software_volume - 0.55).abs() < 1e-6);

    let report = core.last_legacy_sync_report().unwrap();
    assert!(report.found);
    assert_eq!(report.tracks_synced, 1);

    let pref = twilight_db::personal::get_preference(
        core.db(),
        &twilight_db::personal::build_target_key("entity", "track", "leg_1"),
    )
    .unwrap();
    assert_eq!(pref, PreferenceState::Favorite);

    core.shutdown().unwrap();
}

#[test]
fn lyric_edits_are_per_recording_and_conflicts_preserve_the_newest_document(){
    let dir=TempDir::new().unwrap();let db=TwilightDb::open(dir.path().join("lyrics.sqlite")).unwrap();
    let path=dir.path().join("lyrics.json");let controller=LyricsSessionController::load_or_default(db.clone(),&path).unwrap();
    let first=LyricTrackOverride{original:Some("first".into()),..Default::default()};
    let linked=dir.path().join("associated.lrc");
    controller.save_sidecar_lrc("one",&linked,"[00:01.00]File original").unwrap();
    let read_link=||db.read(|c|Ok(c.query_row("SELECT lrc_path FROM lyrics_overrides WHERE track_id='one'",[],|r|r.get::<_,String>(0))?)).unwrap();
    let original_link=read_link();
    controller.edit_track_lyrics("one",None,first.clone()).unwrap();
    let (old,_,_)=controller.track_preferences("one");
    controller.edit_track_lyrics("two",None,first.clone()).unwrap();
    controller.toggle_display_layer(1).unwrap();controller.set_global_offset_ms(123).unwrap();
    let mut second=first.clone();second.original=Some("second".into());controller.edit_track_lyrics("one",old.as_ref(),second.clone()).unwrap();
    assert!(controller.edit_track_lyrics("one",old.as_ref(),first).is_err());
    assert_eq!(read_link(),original_link);
    let loaded=LyricsSessionController::load_or_default(db,&path).unwrap();let(entry,vis,offset)=loaded.track_preferences("one");
    assert_eq!(entry.unwrap().original,second.original);assert!(!vis[1]);assert_eq!(offset,123);assert!(loaded.track_preferences("two").0.is_some());
}


#[test]
fn lyric_persistence_failure_keeps_the_active_track_and_display_flags_unchanged(){
    let dir=TempDir::new().unwrap();
    let db=TwilightDb::open(dir.path().join("lyrics.sqlite")).unwrap();
    let parent=dir.path().join("unavailable");let ctrl=LyricsSessionController::load_or_default(db,parent.join("lyrics.json")).unwrap();
    std::fs::write(parent,"cannot be a directory").unwrap();
    assert!(ctrl.edit_track_lyrics("one",None,LyricTrackOverride::default()).is_err());
    assert!(ctrl.set_global_offset_ms(700).is_err());assert!(ctrl.toggle_display_layer(1).is_err());
    assert_eq!(ctrl.track_preferences("one"),(None,[true,true,false],0));
}
